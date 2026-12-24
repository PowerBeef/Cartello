"""Repair narrow storage-only constants in the pinned ParaLLEl-RDP SPIR-V bank.

Keep the vendored source untouched. The optimizer folded several conversions
into OpConstant, which needs Int8/Int16 arithmetic even on a storage-only
path (VUID-VkShaderModuleCreateInfo-pCode-08737). Convert at the store instead,
so the same module works on devices without small-integer arithmetic.
"""
import argparse
from pathlib import Path
import re
import struct
import subprocess

SOURCE = Path(__file__).resolve().parents[2] / "parallel-rdp/parallel-rdp-standalone/parallel-rdp"
OP_CAPABILITY, OP_TYPE_INT, OP_CONSTANT, OP_STORE, OP_UCONVERT = 17, 21, 43, 62, 113
INT8, INT16 = 39, 22


def repair(words):
    if words[0] != 0x07230203:
        raise ValueError("Missing SPIR-V header")
    code = words[:5]
    caps, narrow, constants, used = set(), set(), {}, set()
    unsigned = None
    i = 5
    while i < len(words):
        count, opcode = words[i] >> 16, words[i] & 65535
        if not count or i + count > len(words):
            raise ValueError("Invalid SPIR-V instruction")
        inst = words[i:i+count]
        i += count
        if opcode == OP_CAPABILITY:
            caps.add(inst[1])
        elif opcode == OP_TYPE_INT and inst[3] == 0:
            if inst[2] == 32:
                unsigned = inst[1]
            elif (inst[2] == 8 and INT8 not in caps) or (inst[2] == 16 and INT16 not in caps):
                narrow.add(inst[1])
        elif opcode == OP_CONSTANT and inst[1] in narrow:
            if unsigned is None or count != 4:
                raise ValueError("Unexpected constant in the RDP shader bank")
            constants[inst[2]] = inst[1]
            inst[1] = unsigned
        elif opcode == OP_STORE and inst[2] in constants:
            # A fresh result ID per use keeps definitions in the right block.
            used.add(inst[2])
            code.extend([(4 << 16) | OP_UCONVERT, constants[inst[2]], code[3], inst[2]])
            inst[2] = code[3]
            code[3] += 1
        code.extend(inst)
    if used != constants.keys():
        raise ValueError("Unexpected narrow constant use. Recheck the pinned shader bank.")
    return code


def generate(directory, validate):
    header = (SOURCE / "shaders/slangmosh.hpp").read_text()
    start = header.index("{", header.index("uint32_t spirv_bank[]")) + 1
    end = header.index("};", start)
    words = [int(s, 16) for s in re.findall(r"0x([0-9a-f]+)u", header[start:end])]
    output = []
    modules = 0
    consumed = 0

    def replace(match):
        nonlocal modules, consumed
        offset, size = map(int, match.groups())
        if offset != consumed or size % 4:
            raise ValueError("Unexpected module order or size")
        consumed += size // 4
        module = repair(words[offset:consumed])
        if validate:
            subprocess.run(["spirv-val", "--target-env", "vulkan1.3", "-"],
                           input=struct.pack(f"<{len(module)}I", *module), check=True)
        replacement = f"spirv_bank + {len(output)}, {4 * len(module)},"
        output.extend(module)
        modules += 1
        return replacement

    tail = re.sub(r"spirv_bank \+ (\d+), (\d+),", replace, header[end:])
    if not modules or consumed != len(words):
        raise ValueError("Incomplete RDP shader bank")
    if directory:
        directory.mkdir(parents=True, exist_ok=True)
        lines = ["".join(f"0x{w:08x}u," for w in output[i:i+8]) for i in range(0, len(output), 8)]
        (directory / "slangmosh.hpp").write_text(header[:start] + "\n" + "\n".join(lines) + "\n" + tail)
    if validate:
        print(f"Validated {modules} RDP shader modules")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--out", type=Path)
    parser.add_argument("--validate", action="store_true")
    args = parser.parse_args()
    generate(args.out, args.validate)
