use cartello_kernels::*;
use proptest::prelude::*;

#[test]
fn saturation_boundaries() {
    let a = [0, 1, -1, i16::MIN, i16::MAX, -2, 2, 256];
    for n in [i16::MIN, -16384, -1, 0, 1, 16384, i16::MAX] {
        assert_eq!(vmudh(a, [n; 8]), scalar(a, [n; 8]));
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(4096))]
    #[test]
    fn products(a: Lanes, b: Lanes) {
        prop_assert_eq!(vmudh(a,b), scalar(a,b));
        let (x,y) = (a.map(|v| v as u16),b.map(|v| v as u16));
        let high = std::array::from_fn(|i| ((u32::from(x[i])*u32::from(y[i]))>>16) as u16);
        prop_assert_eq!(unsigned_high(x,y),high);
    }

    #[test]
    fn byte_order(a: [u8;16], m: [u8;16]) {
        let expected = m.map(|i| if i & 128 != 0 {0} else {a[(i & 15) as usize]});
        prop_assert_eq!(shuffle(a,m),expected);
    }
}
