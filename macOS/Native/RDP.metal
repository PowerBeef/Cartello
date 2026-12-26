#include <metal_stdlib>
using namespace metal;

// All addresses refer to an isolated span of guest words. One lane owns an
// entire word, even when the two RGBA5551 pixels straddle a scanline.
struct Rect {
    uint width, height, left, top, right, bottom, fill, size, field;
    uint count, mode, tile[24], faces[16][120];
};

constant uint magic[16] = { 0,6,1,7, 4,2,5,3, 3,5,2,4, 7,1,6,0 };

constant uint bayer[16] = { 0,4,1,5, 4,0,5,1, 3,7,2,6, 7,3,6,2 };

static int signed14(uint value) { return int(value << 18) >> 18; }
static long edge(uint origin, uint gradient, int dy) {
    return long(int(origin)) * 4 + long(int(gradient)) * dy;
}

static uint dither(uint rgb, uint threshold, uint coverage) {
    uint result = (coverage - 1u) << 5;
    for (uint shift = 8; shift < 32; shift += 8) {
        uint channel = (rgb >> shift) & 255u;
        uint lane=(24u-shift)/8u;
        if ((channel & 7u) > ((threshold >> (3u*lane))&7u)) channel = min(255u, (channel & ~7u) + 8u);
        result |= channel << shift;
    }
    return result;
}

// Non-AA rejects a pixel missing its first sample. It still keeps the
// actual eight-sample count for depth tests and coverage writeback.
static uint samples(constant uint *t, uint x, uint y, bool aa, bool program, thread int2 &first) {
    int yl = signed14(t[1]), ym = signed14(t[2] >> 16), yh = signed14(t[2]);
    bool flip = (t[1] & 0x00800000u) != 0;
    uint inside = 0;
    for (int row = 0; row < 4; ++row) {
        int sy = int(y)*4 + row;
        if (sy < yh || sy >= yl) continue;
        if (program && (sy < int(t[101]) || sy >= int(t[103]))) continue;
        long major = edge(t[5], t[6], sy - (yh & ~3));
        long minor = sy < ym ? edge(t[7], t[8], sy - (yh & ~3)) : edge(t[3], t[4], sy - ym);
        long left = flip ? major : minor;
        long right = flip ? minor : major;
        if (program) {
            left = max(left, long(t[100]) << 16);
            right = min(right, long(t[102]) << 16);
        }
        long pos = (long(x) << 18) + long(row & 1) * 65536;
        for (int column = 0; column < 2; ++column, pos += 131072) {
            if (pos >= left && pos < right) {
                if (!inside) first=int2((row&1)+2*column,row);
                ++inside;
            }
        }
    }
    return !aa && any(first!=int2(0))?0u:inside;
}

// Compress the 18-bit primitive Z. The exponent counts leading ones.
// The primitive path uses dz=1. Planes add the split delta after compression.
static uint compressZ(uint z) {
    uint e = min(clz(~(z << 14)), 7u);
    uint m = (z >> (6u - min(6u,e))) & 2047u;
    return (e << 13) | (m << 2);
}

static int3 components(uint color) {
    return int3((uint3(color) >> uint3(24,16,8)) & 255u);
}
static uint packed(int3 c) {
    uint3 v=uint3(clamp(c,0,255));
    return (v.x << 24) | (v.y << 16) | (v.z << 8);
}

// Each plane has four contiguous vectors: initial, d/dx, d/de, d/dy.
// Anchor to the major edge and truncate the subpixel correction before
// traversing the span. Integer math keeps signed steps deterministic.
static int attribute(constant uint *t, int base, int stride, uint x, uint y) {
    int line=int(y)-(signed14(t[2])>>2);
    int dx=int(t[base+stride]), de=int(t[base+2*stride]), dy=int(t[base+3*stride]);
    bool offset=((t[1]&0x800000u)!=0)==(int(t[6])<0);
    long major=long(int(t[5])&~1)+(long(int(t[6])&~7)*(4*line+(offset?3:0))>>2);
    long v=long(int(t[base]))+long(de)*line;
    v &= ~511L;
    if (offset) v+=((long(de&~511)-long(dy&~511))*3)>>2;
    v -= ((major>>8)&255)*((dx>>8)&~1);
    return int((v & ~1023L)+long(dx&~31)*(int(x)-int(major>>16)));
}

// W is a signed 1.15 value. Normalize it into [1,2) and interpolate
// the reciprocal between adjacent 1/64 knots in fixed point.
static int knot(int k) {
    // The hardware reciprocal at normalized W=0x4600 rounds down.
    return (1048576+k/2)/k - int(k==70);
}
static int2 project(int3 stw) {
    if (stw.z<=0) return int2(32767);
    uint shift=clz(uint(stw.z))-17u;
    uint norm=uint(stw.z)<<shift;
    int k=int(norm>>8);
    int a=knot(k), b=knot(k+1);
    int reciprocal=a+(((b-a)*int(norm&255u))>>8);
    int2 product=stw.xy*reciprocal;
    return clamp(shift==14u ? product*2 : product>>int(13u-shift),-32768,32767);
}

// Tile coordinates retain five fractional bits until addressing. Apply
// the mask to each tap separately so interpolation crosses wrap seams.
static int adjusted(int v, uint control) {
    uint shift=control&15u;
    return shift<=10u ? v>>int(shift) : int(short(uint(v)<<(16u-shift)));
}
static uint tileAddress(int v, uint extent, uint control) {
    uint bits=(control>>4)&15u;
    if (!bits || (control&512u)) v=clamp(v,0,int(extent)-1);
    if (!bits) return uint(v);
    uint period=1u<<bits;
    bool invert=(control&256u)!=0 && (uint(v)&period)!=0;
    return (uint(v)^(invert?~0u:0u))&(period-1u);
}
static int4 unpack5551(uint v) {
    uint3 rgb=(uint3(v)>>uint3(11,6,1))&31u;
    return int4(int3((rgb<<3)|(rgb>>2)),int(v&1u)*255);
}
static int4 texel(device const uint *mem,constant uint *tile,uint slot,int2 p) {
    constant uint *level=tile+24+slot*3;
    uint descriptor=level[0],control=level[1],w=level[2]&65535u,h=level[2]>>16;
    uint fmt=descriptor&255u;
    uint2 uv=uint2(tileAddress(p.x,w,control),tileAddress(p.y,h,control>>10));
    uint i=uv.y*(descriptor>>17)+uv.x;
    uint base=((descriptor>>8)&511u)*2u;
    uint odd=uv.y&1u;
    if (fmt==6u) {
        uint j=(base+((i>>2)^odd))&511u;
        uint chroma=mem[j]>>(16u*(1u-((i>>1)&1u)));
        int u=int((chroma>>8)&255u)-128, v=int(chroma&255u)-128;
        int y=int((mem[512+j]>>(8u*(3u-(i&3u))))&255u);
        int3 bias=int3(int(tile[18])*v,int(tile[19])*u+int(tile[20])*v,int(tile[21])*u);
        return int4(clamp(y+((bias+128)>>8),0,255),y);
    }
    if (fmt==2u || fmt==3u || fmt==14u) {
        uint j=(base+((i>>1)^odd))&(fmt==3u?511u:1023u);
        uint shift=16u*(1u-(i&1u));
        uint a=(mem[j]>>shift)&65535u;
        if (fmt==2u) return unpack5551(a);
        if (fmt==14u) return int4(int3(a>>8),int(a&255u));
        uint b=(mem[512+j]>>shift)&65535u;
        return int4(a>>8,a&255u,b>>8,b&255u);
    }
    bool nibble=(fmt&3u)==0;
    uint index=nibble?i>>1:i;
    bool table=fmt>=8u && fmt<=10u && (tile[6]&2u);
    if (fmt==10u && !table) {
        uint h=mem[(base+((i>>1)^odd))&1023u]>>(16u*(1u-(i&1u)));
        return int4((h>>8)&255u,h&255u,(h>>8)&255u,h&255u);
    }
    if (fmt==10u) index=i*2u;
    uint limit=table?511u:1023u;
    uint value=(mem[(base+((index>>2)^odd))&limit]>>(8u*(3u-(index&3u))))&255u;
    if (nibble) value=(value>>(4u*(1u-(i&1u))))&15u;
    if (table) {
        uint entry=value+(nibble?((control>>20)&15u)*16u:0u);
        uint pair=mem[512+entry*2]&65535u;
        if (tile[6]&8u) return int4(int3(pair>>8),int(pair&255u));
        return unpack5551(pair);
    }
    if (fmt==8u) return int4(int(value|(((control>>20)&15u)<<4)));
    if (fmt==12u) {
        int v=int(value>>1);
        return int4(int3((v<<5)|(v<<2)|(v>>1)),int(value&1u)*255);
    }
    if (fmt==13u) return int4(int3((value>>4)*17u),int(value&15u)*17);
    return int4(int(value)*(nibble?17:1));
}
static int4 filtered(device const uint *mem,constant uint *tile,uint slot,int2 coord) {
    uint controls=tile[25+slot*3];
    coord=int2(adjusted(coord.x,controls),adjusted(coord.y,controls>>10));
    uint origin=tile[64+slot];
    if (origin) {
        int2 low=int2((origin>>12)&4095u,origin&4095u);
        uint dimensions=tile[26+slot*3];
        int2 size=int2(dimensions&65535u,dimensions>>16);
        int2 high=((((low>>2)+size-1)&1023)<<2)+int2((origin>>24)&3u,(origin>>26)&3u);
        for(int axis=0;axis<2;axis++) {
            uint ctl=controls>>(10*axis);
            bool bounded=(ctl&512u) || !(ctl&240u);
            int relative=coord[axis]-(low[axis]<<3);
            coord[axis]=!bounded ? relative :
                ((coord[axis]>>3)>=high[axis] ? (size[axis]-1)<<5 : max(0,relative));
        }
    }
    int2 p=coord>>5;
    if (!(tile[6]&1u)) return texel(mem,tile,slot,p);
    int2 f=coord&31;
    if ((tile[49]&4096u) && all(f==int2(16))) {
        return (texel(mem,tile,slot,p)+texel(mem,tile,slot,p+int2(1,0))+
            texel(mem,tile,slot,p+int2(0,1))+texel(mem,tile,slot,p+int2(1,1))+2)>>2;
    }
    bool upper=f.x+f.y>=32;
    int4 center=texel(mem,tile,slot,p+int2(upper?1:0));
    int4 right=texel(mem,tile,slot,p+int2(1,0));
    int4 down=texel(mem,tile,slot,p+int2(0,1));
    if (upper) f=int2(32)-f.yx;
    return center+(((right-center)*f.x+(down-center)*f.y+16)>>5);
}

// Each mux reads the signed nine-bit result of the previous stage.
// A, B and D use the RDP's biased extension. C is a signed multiplier.
static int4 extendColor(int4 v) { return ((v+128)&511)-128; }

static int4 combine(constant uint *t,int4 tex0,int4 tex1,int4 shading,int lod,thread int &reference) {
    uint h=t[13], l=t[14];
    int4 input[8]={int4(0),tex0,tex1,int4(components(t[15]),t[15]&255u),
        shading,int4(components(t[16]),t[16]&255u),int4(256),int4(0)};
    for(uint cycle=t[62]!=0?1u:0u;cycle<2;cycle++) {
        uint a=cycle?(h>>5&15):(h>>20&15), b=cycle?(l>>24&15):(l>>28);
        uint c=cycle?(h&31):(h>>15&31), d=cycle?(l>>6&7):(l>>15&7);
        uint e=cycle?(l>>21&7):(h>>12&7), f=cycle?(l>>3&7):(l>>12&7);
        uint g=cycle?(l>>18&7):(h>>9&7), j=cycle?(l&7):(l>>9&7);
        int3 factor=int3(0);
        if (c<=5) factor=input[c].rgb;
        else if (c>=7 && c<=12) factor=int3(input[c-7].a);
        else if (c==13) factor=int3(lod);
        else if (c==14) factor=int3(t[17]);
        int4 lhs=extendColor(int4(input[min(a,7u)].rgb,input[e].a));
        int4 rhs=extendColor(int4(input[min(b,7u)].rgb,input[f].a));
        int4 mul=int4(factor,g==0?lod:(g==6?int(t[17]):input[g].a));
        int4 bias=extendColor(int4(input[d].rgb,input[j].a));
        input[0]=bias+(((lhs-rhs)*(((mul+256)&511)-256)+128)>>8);
        if (!cycle) reference=clamp(extendColor(input[0]).a,0,255);
        input[1]=tex1;
        input[2]=tex0;
    }
    return clamp(extendColor(input[0]),0,255);
}

// Compare neighboring projected coordinates in 10.5 texel units. A
// descending span uses the previous column. Negative differences use the
// one's complement magnitude, which matters at mip boundaries.
struct Footprint { uint first, second; int fraction; };

static Footprint footprint(constant uint *face,constant uint *s,int3 value,int2 center) {
    Footprint f={0, s[61]>1?1u:0u, 0};
    uint flags=s[49];
    // G_TL_TILE holds the tile numbers fixed. A triangle combiner
    // can still read LOD_FRACTION derived from coordinate gradients.
    bool automatic=(flags&0x10000u)!=0;
    if (!automatic && (s[59]==0xe4u || s[59]==0xe5u || !s[13] ||
        (((s[13]>>15)&31u)!=13u && (s[13]&31u)!=13u &&
        ((s[13]>>9)&7u)!=0u && ((s[14]>>18)&7u)!=0u))) return f;
    // A rectangle header has no maximum-level field. In ordinary
    // clamped LOD mode both fetches address the base tile. Its ST
    // values are already in 10.5, with no perspective plane.
    if (s[59]==0xe4u || s[59]==0xe5u) {
        f.second=0;
        f.fraction=255;
        return f;
    }
    int direction=(face[1]&0x800000u)?1:-1;
    int3 vx=value+direction*(int3(face[30],face[31],face[32])&~31);
    int3 vy=value+(int3(face[38],face[39],face[40])&~32767);
    int2 horizontal=(flags&0x80000u)?project(vx>>16):(vx.xy>>16);
    int2 vertical=(flags&0x80000u)?project(vy>>16):(vy.xy>>16);
    int2 dx=horizontal-center,dy=vertical-center;
    int2 scale=max(dx^(dx>>31),dy^(dy>>31));
    uint span=uint(max(scale.x,scale.y));
    bool overflow=(flags&0x80000u) && (min(min(value.z,vx.z),vy.z)<=0);
    bool close=span<32u && !overflow;
    uint level=close?0u:31u-clz(max(1u,span>>5));
    bool far=overflow || span>=16384u || level>=s[58];
    bool sharpen=(flags&0x20000u)!=0, detail=(flags&0x40000u)!=0;
    if (overflow || span>=16384u || (far && !sharpen && !detail)) f.fraction=255;
    else if (close) f.fraction=(detail||sharpen)?int(max(s[60],span)*8u)-(sharpen?256:0):0;
    else f.fraction=int(((span<<3)>>level)&255u);
    if (!automatic) return f;
    if (far) level=s[58];
    if (detail) {
        f.first=(level+uint(!close))&7u;
        f.second=(level+1u+uint(!close && !far))&7u;
    } else {
        f.first=level;
        f.second=(far || (close && !sharpen))?level:((level+1u)&7u);
    }
    return f;
}

// A long span can prefetch the major-edge texel of the next valid
// scanline. Compute bounds from all four subrows, including clipped ends.
static int2 spanEnds(constant uint *face, constant uint *s, int y) {
    int yl=signed14(face[1]), ym=signed14(face[2]>>16), yh=signed14(face[2]);
    bool forward=(face[1]&0x800000u)!=0;
    int2 range=int2(32767,-32768);
    for(int row=0;row<4;row++) {
        int sy=y*4+row;
        if(sy<yh || sy>=yl || sy<int(s[53]) || sy>=int(s[55])) continue;
        long a=edge(face[5],face[6],sy-(yh&~3));
        long b=sy<ym ? edge(face[7],face[8],sy-(yh&~3)) : edge(face[3],face[4],sy-ym);
        long lo=max(forward?a:b,long(s[52])<<16);
        long hi=min(forward?b:a,long(s[54])<<16);
        if(lo>hi) continue;
        range.x=min(range.x,int(lo>>18));
        range.y=max(range.y,int(hi>>18));
    }
    return range;
}

// Rasterize 10.2 edges at the same eight sample locations as a triangle.
// For non-AA output the top-left sample must be present. ST advances
// from the fractional major X edge and the first integer scanline.
static uint rectSamples(constant uint *face,uint x,uint y,bool aa,bool program,thread int2 &first) {
    int2 lo=int2((face[2]>>12)&4095u,face[2]&4095u);
    int2 hi=int2((face[1]>>12)&4095u,face[1]&4095u);
    if (program) {
        lo=max(lo,int2(face[100],face[101]));
        hi=min(hi,int2(face[102],face[103]));
    }
    if (all(((lo|hi)&3)==int2(0))) return 8u;
    uint count=0;
    int2 origin=4*int2(x,y);
    for (int row=0;row<4;++row) {
        for (int col=0;col<2;++col) {
            int2 point=int2((row&1)+2*col,row);
            int2 p=origin+point;
            if (all(p>=lo) && all(p<hi)) {
                if (!count) first=point;
                ++count;
            }
        }
    }
    return (!aa && any(first!=int2(0)))?0u:count;
}
static int2 rectangleST(constant uint *face,constant uint *s,uint x,uint y) {
    int2 step=int2(short(s[8]>>16),short(s[8]));
    int2 distance=int2(int(4*x)-int((face[2]>>12)&4095u),int(4*(y-s[3])));
    // TextureRectangleFlip interchanges the axes, retaining the
    // independent signed S and T increments and starting coordinates.
    if (s[59]==0xe5u) distance=distance.yx;
    return int2(short(s[7]>>16),short(s[7]))+((distance*step)>>7);
}

static int2 lookAhead(constant uint *face, constant uint *s,int3 value,uint x,uint y,bool rect) {
    if (rect) {
        return rectangleST(face,s,x+1,y);
    }
    bool forward=(face[1]&0x800000u)!=0;
    int2 bounds=spanEnds(face,s,int(y));
    int end=forward?bounds.y:bounds.x;
    int line=int(y)-(signed14(face[2])>>2);
    bool offset=forward==(int(face[6])<0);
    long major=edge(face[5],face[6],4*line+(offset?3:0));
    int base=int(major>>18);
    int3 adjacent=value+(forward?1:-1)*(int3(face[30],face[31],face[32])&~31);
    if (end==int(x) && abs(end-base)>=8) {
        int2 next=spanEnds(face,s,int(y)+1);
        if (next.x<=next.y) {
            uint start=uint((major+4L*int(face[6]))>>18);
            for(int c=0;c<3;c++) adjacent[c]=attribute(face,26+c,4,start,y+1);
        }
    }
    return (s[6]&4u)?project(adjacent>>16):(adjacent.xy>>16);
}

static int4 material(device const uint *mem,constant uint *face,constant uint *s,
                    int3 value,int4 shading,bool rectangle,uint x,uint y,thread int &reference) {
    int2 st=rectangle?value.xy:((s[6]&4u)?project(value>>16):(value.xy>>16));
    Footprint f=footprint(face,s,value,st);
    int4 tex0=filtered(mem,s,f.first,st);
    if (s[62]!=0) {
        int4 next=s[62]==2 ? filtered(mem,s,0,lookAhead(face,s,value,x,y,rectangle)) : tex0;
        return combine(s,tex0,next,shading,f.fraction,reference);
    }
    if (s[6]&16u) {
        int4 tex1=f.first==f.second?tex0:filtered(mem,s,f.second,st);
        return combine(s,tex0,tex1,shading,f.fraction,reference);
    }
    return s[13]==0xfc121824u?((shading*tex0+128)>>8):tex0;
}

// A depth word stores a 14-bit compressed Z and the upper two bits of
// delta Z. The other two bits occupy the hidden RDRAM plane.
static uint expandZ(uint word) {
    uint exponent=(word>>13)&7u;
    return 262144u-(262144u>>exponent)+(((word>>2)&2047u)<<(6u-min(exponent,6u)));
}

struct Pixel {
    uint count, memory;
    bool overflow, blend;
    uint2 shifts;
};

static bool depthTest(constant uint *face,uint mode,uint x,uint y,int2 first,
                      thread Pixel &p,thread uint &stored) {
    bool aa=(mode&8u)!=0;
    p.overflow=p.count+p.memory>=8;
    p.blend=(mode&0x4000u)!=0;
    p.shifts=uint2(0,4);
    if (!(mode&0x30u)) {
        p.blend|=aa && !p.overflow;
        return true;
    }
    uint incoming=face[9], dz=face[105];
    if (!(mode&4u)) {
        int z=attribute(face,42,1,x,y);
        int value=(z>>10)*4+first.x*(int(face[43])>>10)+first.y*(int(face[45])>>10);
        incoming=uint(clamp(value>>5,0,262143));
        uint slope=0;
        for (uint i=43;i<=45;i+=2) {
            int step=int(face[i])>>16;
            slope+=uint(step<0?~step:step)&32767u;
        }
        dz=1u<<min(15u,32u-clz(slope));
    }
    uint exponent=31u-clz(max(dz,1u));
    if (mode&16u) {
        uint z=expandZ(stored);
        uint oldExp=((stored&3u)<<2)|((stored>>16)&3u);
        uint oldDelta=1u<<oldExp;
        p.shifts=uint2(clamp(int2(int(exponent)-int(oldExp),int(oldExp)-int(exponent)),0,4));
        uint precision=(stored>>13)&15u;
        bool shared=precision<3 && oldDelta==32768u;
        if (precision<3) oldDelta=shared?65535u:max(oldDelta*2,16u>>precision);
        uint shift=31u-clz(oldDelta|dz);
        uint band=8u<<shift;
        bool front=incoming<z, blank=z==262143u;
        bool near=shared || incoming<=z+band;
        bool far=shared || incoming+band>=z;
        p.blend|=aa && !p.overflow && far;
        bool accept=blank || (p.overflow?front:near);
        switch ((mode>>10)&3u) {
            case 1: // Interpenetration attenuates coverage in the shared band.
                if (front && far && p.overflow) {
                    uint distance=((z>>shift)-(incoming>>shift))&15u;
                    p.count=min(8u,(distance*p.count)>>3);
                    accept=true;
                }
                break;
            case 2: accept=blank || front; break;
            case 3: accept=near && far && !blank; break;
        }
        if (!accept || (aa && !p.count)) return false;
    } else p.blend|=aa && !p.overflow;
    if (mode&32u)
        stored=compressZ(incoming)|(exponent>>2)|((exponent&3u)<<16);
    return true;
}

// The RDP divider feeds back a 3-bit remainder. The carry selects
// addition or subtraction on the next bit. Preserve its finite width even
// for a numerator above the range of a normal eight-bit quotient.
static int3 divideColor(int3 numerator,int denominator) {
    if (denominator==8) return numerator>>3;
    int3 remainder=(numerator>>8)-denominator;
    int3 result=0;
    for(int bit=7;bit>=0;--bit) {
        int3 term=denominator+(result&1)*(16-2*denominator);
        remainder=2*(remainder&7)+((numerator>>bit)&1)+term;
        result=2*result+((remainder>>4)&1);
    }
    return result;
}

// One or two fixed-point blender stages. The inverse-alpha input is
// complemented before reducing to five bits. The second weight adds one.
static int3 blendStage(uint mode,uint stage,int4 pixel,int shadeAlpha,uint memory,
                       uint blend,uint fog,Pixel p,bool finalStage) {
    int3 colors[4]={pixel.rgb,components(memory),components(blend),components(fog)};
    int3 a=colors[(mode>>(30-stage))&3u], b=colors[(mode>>(22-stage))&3u];
    uint src=(mode>>(26-stage))&3u, dst=(mode>>(18-stage))&3u;
    if (finalStage) {
        if ((mode&128u) && !p.overflow) return b;
        if (!p.blend || (src==0 && dst==0 && pixel.a==255)) return a;
    }
    int factors[4]={pixel.a,int(fog&255u),shadeAlpha,0};
    int u=factors[src];
    int v=dst==0?255-u:(dst==1?int(p.memory<<5):(dst==2?255:0));
    u>>=3;v>>=3;
    if (dst==1) {u=(u>>p.shifts.x)&60;v=(v>>p.shifts.y)|3;}
    int3 sum=a*u+b*(v+1);
    if (finalStage && !(mode&0x4000u))
        return divideColor((sum>>2)&2047, (u>>2)+(v>>2)+1);
    return (sum>>5)&255;
}

static uint coverage(Pixel p,uint mode) {
    switch ((mode>>8)&3u) {
        case 1: return (p.count+p.memory)&7u;
        case 2: return 7u;
        case 3: return p.memory;
        default: return p.blend?min(7u,p.memory+p.count):((p.count-1)&7u);
    }
}

static uint shade(constant uint *t,uint x,uint y,uint background,constant Rect &r,
                  device const uint *mem,thread uint &stored) {
    constant uint *s=t+48;
    bool program=r.mode>=10;
    uint mode=program?s[48]:(r.mode==2?0x230u:8u);
    if(program && (s[22]&2u) && ((y^s[22])&1u)) return background;
    if(program && (4*x+3<s[52] || 4*y+3<s[53] || 4*x>=s[54] || 4*y>=s[55])) return background;
    uint kind=(t[1]>>24)&7u;
    bool rectangle=s[59]==0xe4 || s[59]==0xe5;
    int2 first=int2(0);
    int4 shading=int4(components(t[0]),int(t[0]&255u));
    int3 value=int3(0);
    uint count=8;
    if (rectangle || s[59]==0xf6) {
        if (x<s[2]||y<s[3]||x>=s[4]||y>=s[5]) return background;
        if ((s[49]>>20&3u)==2u) {
            // A copy iteration transfers four consecutive 16-bit texels.
            // Screen fractions are ignored and both endpoints participate.
            int2 uv=int2(short(s[7]>>16),short(s[7]));
            uv+=int2(int(x-s[2])<<5,(int(y-s[3])*int(short(s[8])))>>5);
            uv=int2(adjusted(uv.x,s[25]),adjusted(uv.y,s[25]>>10));
            uv-=int2((s[64]>>12)&4095u,s[64]&4095u)<<3;
            int4 sample=texel(mem+s[56]*1024u,s,0,uv>>5);
            if ((mode&1u) && sample.a==0) return background;
            return packed(sample.rgb)|(sample.a!=0?224u:0u);
        }
        count=rectSamples(t,x,y,(mode&8u)!=0,program,first);
        if (!count) return background;
        value.xy=rectangleST(t,s,x,y);
        if ((t[1]>>24)==0xf6u && (s[6]&4u)) value.xy=project(int3(0));
    } else {
        count=samples(t,x,y,(mode&8u)!=0,program,first);
        if(!count) return background;
        if (kind&4u) {
            for(int c=0;c<4;++c) {
                int channel=attribute(t,10+c,4,x,y);
                int2 slope=int2(int(t[14+c]),int(t[22+c]))>>14;
                shading[c]=clamp(((channel>>14)*4+first.x*slope.x+first.y*slope.y)>>4,0,255);
            }
        }
        if (kind&2u) for(int c=0;c<3;++c) value[c]=attribute(t,26+c,4,x,y);
    }
    int reference=-1;
    int4 color=shading;
    if(s[61]!=0u) color=material(mem+s[56]*1024u,t,s,value,shading,rectangle,x,y,reference);
    else if (s[13]!=0u) color=combine(s,int4(0),int4(0),shading,0,reference);
    // Interlaced scissoring advances the dither matrix only once per
    // active line. Keep physical Y for coverage, gradients and depth.
    uint matrix=((y >> ((s[22]>>1)&1u))&3u)*4u+(x&3u);
    uint rgbThreshold=(s[49]&64u)?bayer[matrix]:magic[matrix];
    // RGB noise has three independent 3-bit lanes. The alpha selector
    // is independent, including the inverted matrix and disabled modes.
    uint rgbMode=(s[49]>>6)&3u, alphaMode=(s[49]>>4)&3u;
    uint noise=0;
    if (rgbMode==2u || alphaMode==2u || (mode&3u)==3u) {
        uint3 seed=uint3(x,y,s[63]);
        for (int round=0;round<3;round++) seed=(seed.yzx^(seed>>8))*1103515245u;
        noise=seed.x>>16;
    }
    int threshold=int(alphaMode==0u?rgbThreshold:alphaMode==1u?7u-rgbThreshold:alphaMode==2u?noise&7u:0u);
    rgbThreshold=rgbMode==2u?noise:rgbThreshold*73u;
    // Two-cycle alpha comparison uses the *first* combiner output, with
    // the original coverage count. Blending uses the final cycle.
    int compareAlpha=int(((mode&2u)?noise:s[51])&255u);
    if (reference>=0 && (mode&1u)) {
        reference+=int(reference==255);
        if (mode&0x2000u)
            reference=(mode&0x1000u)?(reference*int(count)+4)>>3:int(count)*32;
        else reference+=threshold;
        if (reference<compareAlpha) return background;
    }
    int alpha=color.a+int(color.a==255);
    int weighted=int(count)*32;
    if (mode&0x1000u) {
        weighted=(alpha*int(count)+4)>>3;
        count=uint(weighted>>5);
        if ((mode&8u) && !count) return background;
    }
    color.a=min((mode&0x2000u)?weighted:alpha+threshold,255);
    if (reference<0 && (mode&1u) && color.a<compareAlpha) return background;
    Pixel p;
    p.count=count;
    p.memory=(mode&64u)?((background>>5)&7u):7u;
    if(!depthTest(t,mode,x,y,first,p,stored)) return background;
    int shadeAlpha=min(shading.a+threshold,255);
    bool two=(s[6]&16u)!=0;
    if (two) color.rgb=blendStage(mode,0,color,shadeAlpha,background,s[51],s[50],p,false);
    color.rgb=blendStage(mode,two?2u:0u,color,shadeAlpha,background,s[51],s[50],p,true);
    uint result=(s[49]&0xc0u)==0xc0u ? packed(color.rgb)|(coverage(p,mode)<<5)
                                               : dither(packed(color.rgb),rgbThreshold,coverage(p,mode)+1u);
    if (r.mode==6) {
        stored=((result>>5)&3u)<<16;
        uint halfword=((result>>16)&0xf800u)|((result>>13)&0x7c0u)|
                      ((result>>10)&0x3eu)|((result>>7)&1u);
        return halfword*0x10001u;
    }
    return result;
}

kernel void fill_words(device uint *surface [[buffer(0)]],
                       constant Rect &rect [[buffer(1)]],
                       uint index [[thread_position_in_grid]]) {
    uint lanes = rect.size == 2 ? 2u : 1u;
    uint bits = surface[index];
    for (uint lane = 0; lane < lanes; ++lane) {
        uint pixel = index * lanes + lane;
        uint x = pixel % rect.width;
        uint y = pixel / rect.width;
        if ((rect.field & 2u) && ((y ^ rect.field) & 1u)) continue;
        if (x >= rect.left && x < rect.right && y >= rect.top && y < rect.bottom) {
            uint mask = lanes == 2 ? (0xffffu << (16u * (1u - lane))) : 0xffffffffu;
            // One thread owns the packed word. Replay spans in guest order
            // so overlapping primitives never race for the same pixel.
            uint color = rect.mode>=10 && rect.tile[0]?bits:rect.fill;
            uint plane = (rect.width * rect.height + lanes-1u)/lanes;
            uint z = (rect.mode == 2 || rect.mode == 11) ? surface[plane + pixel] : 0u;
            if (rect.mode == 6) z = ((color >> (16u*(1u-lane)))&1u)*0x30000u;
            bool packed16 = rect.mode>=10 && lanes==2;
            uint pixels=rect.width*rect.height;
            uint hiddenBase=plane+(rect.mode==11?pixels:0u);
            uint shift=16u*(1u-lane);
            if (packed16) {
                uint halves=(color>>shift)&65535u;
                uint low=rect.tile[0]?surface[hiddenBase+pixel]:((halves&1u)*3u);
                color=((halves&0xf800u)<<16)|((halves&0x7c0u)<<13)|((halves&0x3eu)<<10)|
                      ((halves&1u)<<7)|(low<<5);
            }
            uint textures=hiddenBase+(packed16?pixels:0u);
            for (uint i = 0; i < rect.count; ++i) {
                color = shade(rect.faces[i], x, y, color, rect, surface+textures, z);
                // The next primitive sees the quantized destination.
                if (packed16) color &= 0xf8f8f8e0u;
            }
            if (packed16) {
                surface[hiddenBase+pixel]=(color>>5)&3u;
                color=(((color>>16)&0xf800u)|((color>>13)&0x7c0u)|((color>>10)&0x3eu)|((color>>7)&1u))<<shift;
            }
            if (rect.mode == 2 || rect.mode == 6 || rect.mode == 11) surface[plane + pixel] = z;
            bits = (bits & ~mask) | (color & mask);
        }
    }
    surface[index] = bits;
}

// Coverage reconstruction precedes divot removal and scaling. Keep coverage
// beside the filtered color until the median decision has been made.
struct Scan { uint width,height,size,stride,tile[7]; };
static int4 viFetch(device const uint *src, thread const Scan &r, int2 pos) {
    int2 bounded=clamp(pos+int2(0,1),int2(0),int2(r.width-1,r.height-1));
    uint i=uint(bounded.y)*r.stride+uint(bounded.x);
    bool aa=(r.tile[4]&0x200u)==0;
    if (r.size==3) {
        uint bits=src[i];
        return int4(components(bits),aa?int((bits>>5)&7):7);
    }
    uint word=src[i>>1]>>(16*(1-(i&1u)));
    uint lanes=src[(r.width*r.height)/2+(i>>2)];
    uint cvg=((word&1u)<<2) | ((lanes>>(8*((i^1u)&3u)))&3u);
    return int4(int3((uint3(word)>>uint3(11,6,1))&31u)<<3,aa?int(cvg):7);
}

constant int2 neighbors[6]={int2(-1,-1),int2(1,-1),int2(-2,0),
                            int2(2,0),int2(-1,1),int2(1,1)};

static int4 viRestore(device const uint *src,thread const Scan &r,int2 pos) {
    int4 center=viFetch(src,r,pos);
    if (center.a==7) {
        if (r.tile[4]&0x10000u) {
            int3 adjustment=0;
            for(int j=-1;j<=1;j++) for(int k=-1;k<=1;k++) {
                if (k==0 && j==0) continue;
                int3 delta=(viFetch(src,r,pos+int2(k,j)).rgb>>3)-(center.rgb>>3);
                adjustment+=clamp(delta,-1,1);
            }
            center.rgb=((center.rgb&248)+adjustment)&255;
        }
        return center;
    }
    // Rank full-coverage neighbors independently for each channel.
    int3 lo=center.rgb, hi=lo, lower=lo, upper=lo;
    for (int j=0; j<6; ++j) {
        int4 other=viFetch(src,r,pos+neighbors[j]);
        if (other.a!=7) continue;
        lower=clamp(other.rgb,lo,lower);
        upper=clamp(other.rgb,upper,hi);
        lo=min(lo,other.rgb);
        hi=max(hi,other.rgb);
    }
    int present=1+center.a;
    center.rgb=((center.rgb*(2*present-8)+(lower+upper)*(8-present)+4)>>3)&255;
    return center;
}

static int3 viColor(device const uint *src,thread const Scan &r,int2 pos) {
    int4 mid=viRestore(src,r,pos);
    if (!(r.tile[4]&16u)) return mid.rgb;
    int4 a=viRestore(src,r,pos-int2(1,0)), b=viRestore(src,r,pos+int2(1,0));
    if ((a.a & mid.a & b.a)==7) return mid.rgb;
    return clamp(mid.rgb,min(a.rgb,b.rgb),max(a.rgb,b.rgb));
}

static int3 viMix(int3 a, int3 b, int f) {
    return a+(((b-a)*f+16)>>5);
}

// The synthetic comparison uses the same deterministic noise sequence as
// the pinned ares VI. This seed depends only on field and active coordinates.
static int3 viTransfer(int3 color, uint control, uint3 location) {
    uint bits=0;
    if (control&4u) {
        for (int i=0;i<3;i++)
            location=1103515245u*(location.yzx^(location>>8));
        bits=location.x>>16;
    }
    if (control&8u) {
        uint3 offset=uint3(bits&63u,(bits>>6)&63u,((bits>>9)&56u)|(bits&7u));
        // The LUT is twice the integer square root of the 14-bit input.
        uint3 input=(uint3(color)<<6)+offset;
        uint3 root=uint3(sqrt(float3(input)));
        root+=uint3((root+1)*(root+1)<=input);
        root-=uint3(root*root>input);
        return int3(root<<1);
    }
    return min(color+int3((uint3(bits)>>uint3(0,1,2))&1u),255);
}

static uchar4 resample(device const uint *src,thread const Scan &r,uint i) {
    int x=int(i%640), y=int(i/640);
    bool pal=r.tile[5]>=600;
    int hbase=pal?128:108, vbase=pal?45:35;
    int left=int((r.tile[0]>>16)&1023)-hbase, right=int(r.tile[0]&1023)-hbase;
    int top=(int((r.tile[1]>>16)&1023)-vbase)>>1, bottom=(int(r.tile[1]&1023)-vbase)>>1;
    if (x<left+8 || x>=right-7 || y<top || y>=bottom) return uchar4(0);
    uint2 scale=uint2(r.tile[2],r.tile[3]);
    uint2 localPos=uint2(x-left,y-top);
    uint2 uv=(scale&4095u)*localPos+((scale>>16)&4095u);
    int2 p=int2(uv>>10);
    if (r.height==4) p.y=0;
    int3 result=viColor(src,r,p);
    if ((r.tile[4]&0x300u)!=0x300u) {
        int2 frac=int2((uv>>5)&31u);
        if (frac.y) result=viMix(result,viColor(src,r,p+int2(0,1)),frac.y);
        if (frac.x) {
            int3 b=viColor(src,r,p+int2(1,0));
            if (frac.y) b=viMix(b,viColor(src,r,p+int2(1,1)),frac.y);
            result=viMix(result,b,frac.x);
        }
    }
    if (r.tile[4]&12u) result=viTransfer(result,r.tile[4],uint3(localPos,r.tile[6]));
    return uchar4(uchar3(result),255);
}

// Unfiltered source expansion remains available alongside display output.
kernel void scanout(device const uint *surface [[buffer(0)]],
                    constant Rect &rect [[buffer(1)]],
                    device uchar4 *out [[buffer(2)]],
                    uint pixel [[thread_position_in_grid]]) {
    if (rect.mode == 7 || rect.mode == 12) {
        Scan line;
        if (rect.mode==12) {
            device const uint *record=surface+(pixel/640u)*9u;
            if(!record[7]) {out[pixel]=uchar4(0);return;}
            line.width=record[7]; line.stride=record[7];
            line.height=4; line.size=3;
            for (int k=0;k<7;k++) line.tile[k]=record[k];
            out[pixel]=resample(surface+record[8],line,pixel);
        } else {
            line.width=rect.width; line.stride=rect.width;
            line.height=rect.height; line.size=rect.size;
            for (int k=0;k<7;k++) line.tile[k]=rect.tile[k];
            out[pixel]=resample(surface,line,pixel);
        }
    } else if (rect.size == 2) {
        uint halfword = (surface[pixel / 2] >> (16u * (1u - (pixel & 1u)))) & 0xffffu;
        uint3 rgb = (uint3(halfword) >> uint3(11, 6, 1)) & 31u;
        out[pixel] = uchar4(uchar3((rgb << 3) | (rgb >> 2)), 255);
    } else {
        uint color = surface[pixel];
        out[pixel] = uchar4(color >> 24, color >> 16, color >> 8, 255);
    }
}

// Display scaling happens after the VI. Nothing here affects RDRAM.
kernel void show_field(constant Rect &rect [[buffer(1)]],
                       device const uchar4 *field [[buffer(2)]],
                       texture2d<float,access::write> out [[texture(0)]],
                       uint2 xy [[thread_position_in_grid]]) {
    float2 size=float2(out.get_width(),out.get_height());
    float2 display=float2(4,3)*min(size.x/4,size.y/3);
    float2 uv=(float2(xy)+0.5f-(size-display)*0.5f)/display;
    float3 rgb=0;
    if (all(uv>=0) && all(uv<1)) {
        uint2 dims=uint2(640u,rect.height);
        uint2 p=min(dims-1,uint2(uv*float2(dims)));
        rgb=float3(field[p.y*640u+p.x].rgb)*(1.0f/255.0f);
    }
    out.write(float4(rgb,1),xy);
}
