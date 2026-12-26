"""Run the isolated native renderer and clock checks. No Cartello bundle is modified."""
from pathlib import Path
import os
import subprocess
import tempfile

from save_compatibility import MUTATION, fixture


def main():
    source = Path(__file__).resolve().parents[1] / 'Native'
    component = subprocess.check_output(['xcodebuild', '-showComponent', 'MetalToolchain'], text=True)
    identifier = next(line.partition(':')[2].strip() for line in component.splitlines()
                      if line.startswith('Toolchain Identifier:'))
    with tempfile.TemporaryDirectory(prefix='cartello-metal-') as temp:
        for mb in (4, 8):
            _, members = fixture(mb)
            # Only the digest-locked synthetic archives have this unique
            # sentinel. Verify both length fields instead of assuming a fixed
            # offset inside the variable-length Postcard device record.
            device = members['device']
            begin = device.index(MUTATION) - 0x100000
            end = begin + (mb << 20)
            length = bytes([128, 128, 128, mb // 2])
            if begin < 4 or device[begin-4:begin] != length or device[end:end+4] != length:
                raise ValueError('Unexpected fixture RAM span')
            (Path(temp) / f'{mb}-rdram').write_bytes(device[begin:end])
            (Path(temp) / f'{mb}-rdp_state').write_bytes(members['rdp_state'])

        def build(*args, **kwargs):
            subprocess.run(args, cwd=temp, check=True, timeout=90, **kwargs)
        tools = ['xcrun', '--toolchain', identifier, '--sdk', 'macosx']
        build(*tools, 'metal', '-std=metal4.1', '-mmacosx-version-min=27.0', '-c',
              source / 'RDP.metal', '-o', 'probe.air')
        build(*tools, 'metallib', 'probe.air', '-o', 'probe.metallib')
        build('xcrun', 'clang++', '-std=c++20', '-fobjc-arc', '-O2', '-Wall', '-Werror',
              '-mmacosx-version-min=27.0', '-c', source / 'Metal.mm', '-o', 'metal.o')
        build('rustc', '--edition=2024', '--test', source / 'machine.rs', '-C', 'link-arg=metal.o',
              '-lframework=Foundation', '-lframework=Metal', '-lframework=AppKit', '-lframework=QuartzCore', '-lc++', '-o', 'machine')
        build('./machine', '--test-threads=1', env=dict(os.environ, CARTELLO_TEST_METALLIB='probe.metallib'))


if __name__ == '__main__':
    main()
