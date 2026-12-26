"""Read-only result readers. Only the local synthetic runners produce accepted IDs.

Run a reader directly, for example `agents.py list_runs` or `agents.py compare_runs measure-abcd1234`.
The results, instruments and serena arguments start the optional MCP servers instead.
"""
import json
import os
from pathlib import Path
import re
import sys

ROOT = Path(__file__).resolve().parents[2]
LAB = ROOT / 'target/lab'
ID = re.compile(r'[a-z][a-z0-9-]{0,24}-[a-z0-9_]{8}')


def artifact(area, run_id, filename):
    if not ID.fullmatch(run_id):
        raise ValueError('Invalid run ID')
    path = LAB / area / run_id / filename
    if path.resolve(strict=True) != path:
        raise ValueError('Linked artifacts are not supported')
    return path


def read(area, run_id, filename):
    path = artifact(area, run_id, filename)
    if not path.is_file() or path.stat().st_size > 1024 * 1024:
        raise ValueError('Unexpected output size')
    return path.read_text()


def list_runs() -> list[str]:
    """List up to 50 recent local synthetic run IDs."""
    runs = []
    for area, name in (('results', 'summary.json'), ('behavior', 'report.json'), ('traces', 'diagnostic.json')):
        for path in (LAB / area).glob('*/' + name):
            run_id = path.parent.name
            if ID.fullmatch(run_id) and path.resolve() == path:
                if area == 'results' and not run_id.startswith(('measure-', 'pair-')):
                    continue
                if area == 'behavior':
                    try:
                        first_divergence(run_id)
                    except (OSError, ValueError, KeyError, TypeError):
                        continue
                runs.append((path.stat().st_mtime, run_id))
    return [run_id for _, run_id in sorted(runs, reverse=True)[:50]]


def first_divergence(run_id: str) -> dict:
    """Read the first differing observation of a synthetic ares replay."""
    from ares_reference import REV, LIB_HASH, stamp, sha
    from compare import OPTIONS
    if not run_id.startswith('ares-'):
        raise ValueError('Expected a synthetic ares result')
    data = json.loads(read('behavior', run_id, 'report.json'))
    if (data.get('synthetic') is not True or data.get('reference') != 'ares' or data.get('schema') != 2
            or data.get('revision') != REV or data.get('adapter') != stamp() or data.get('boots') != 3):
        raise ValueError('Unexpected behavior reference')
    hashes = data['runs']
    candidate = data['candidate']
    if (set(hashes) != {'ares', 'candidate'} or data['settings'] != OPTIONS
            or data['runner'] != sha((ROOT / 'macOS/Tests/compare.py').read_bytes())
            or candidate['variant'] != 'profile' or candidate['services'] is not False
            or data['renderer'] != LIB_HASH or data['memory'] not in (4, 8)
            or data['region'] != 'NTSC' or not 61 <= data['fields'] <= 107880
            or data['polls'] not in (0, data['fields'] - 1) or data['ai_words'] != 2*data['polls']):
        raise ValueError('Invalid replay manifest')
    digests = [data['binary'], data['case'], data['script'], data['boot_code'],
               candidate['source'], candidate['binary'], candidate['player']]
    for sequence in hashes.values():
        if not isinstance(sequence, list) or len(sequence) != 3 or len(set(sequence)) != 1:
            raise ValueError('Incomplete or unstable run')
        digests.extend(sequence)
    if any(not re.fullmatch('[0-9a-f]{64}', digest) for digest in digests):
        raise ValueError('Missing provenance')
    status = data['status']
    if (hashes['ares'] == hashes['candidate']) != (status == 'pass'):
        raise ValueError('Disagreeing hashes and verdict')
    delta = data.get('divergence')
    if status == 'pass' and delta is None:
        return {'match': True}
    if status != 'diverged' or not delta or delta['stage'] not in ('polls', 'vi', 'ai', 'rgb', 'length'):
        raise ValueError('Incomplete replay')
    if not 0 <= delta['field'] < data['fields']:
        raise ValueError('Invalid divergence location')
    return dict(match=False, stage=delta['stage'], field=int(delta['field']))


def compare_runs(run_id: str) -> dict:
    """Recompute one candidate measurement or one comparison with Cartello 1.0 from its rows."""
    if run_id.startswith('pair-'):
        from compare_builds import summarize_pairs as summarize
    elif run_id.startswith('measure-'):
        from compare_runs import summarize_current as summarize
    else:
        raise ValueError('Expected a measurement')
    rows = [json.loads(row) for row in read('results', run_id, 'rows.jsonl').splitlines()]
    plan = json.loads(read('results', run_id, 'manifest.json'))
    report = summarize(rows, plan)
    if json.loads(read('results', run_id, 'summary.json')) != report:
        raise ValueError('Summary does not match rows')
    return report


def diagnostic(run_id):
    data = json.loads(read('traces', run_id, 'diagnostic.json'))
    if data['diagnostic'] is not True or data['schema'] != 1 or data['row']['driver'] != 'kosmickrisp':
        raise ValueError('Expected a synthetic profile')
    return data


def summarize_hitches(run_id: str) -> dict:
    """Give diagnostic field counts and the ten longest observed intervals."""
    row = diagnostic(run_id)['row']
    worst = sorted(row['slow_fields'], key=lambda s: -float(s['ms']))[:10]
    return dict(diagnostic=True, over_25ms=int(row['over_25ms']), over_50ms=int(row['over_50ms']),
                worst=[dict(field=int(s['field']), ms=float(s['ms'])) for s in worst])


async def analyze(run_id, mode):
    from apple_instruments_mcp.server import analyze_allocations_trace, analyze_time_profiler_trace
    if diagnostic(run_id)['mode'] != mode:
        raise ValueError('Wrong trace type')
    path = artifact('traces', run_id, 'player.trace')
    handler = analyze_time_profiler_trace if mode == 'time' else analyze_allocations_trace
    output = await handler(str(path), bundle_id='CartelloPlayer')
    if mode == 'time':
        # The community report groups by methods and can omit native frames.
        # Keep Xcode's inclusive sample weights separate from its CPU estimate.
        import subprocess
        native = subprocess.check_output(
            ['xcrun', 'xctrace', 'show', path, '--track', 'Time Profiler',
             '--calltree', 'Profile', '--top-functions'], text=True, timeout=30)
        frames = [line[:200] for line in native.splitlines()
                  if any(symbol in line for symbol in ('rdp_', 'RDP::', 'Vulkan::', 'Player.main', 'cartello'))]
        output = 'Xcode inclusive samples\n' + '\n'.join(frames[:15]) + '\n\n' + output
    return output.replace(str(ROOT), '<checkout>').replace(str(Path.home()), '~')[:6000]


async def analyze_time(run_id: str) -> str:
    """Analyze one existing synthetic Time Profiler trace."""
    return await analyze(run_id, 'time')


async def analyze_allocations(run_id: str) -> str:
    """Analyze one existing synthetic Allocations trace."""
    return await analyze(run_id, 'allocations')


def serena():
    command = LAB / 'analysis/bin/serena'
    if not command.exists():
        raise SystemExit('Run python3 -B macOS/Tools/setup.py agents first')
    home = LAB / 'toolchain'
    os.environ.update(SERENA_HOME=str(LAB / 'serena'), CARGO_NET_OFFLINE='true',
                      CARGO_HOME=str(ROOT / 'target/cargo-home'), RUSTUP_HOME=str(home),
                      RUSTUP_TOOLCHAIN='1.100.1', PATH=f'{home}/cargo/bin:{os.environ["PATH"]}')
    os.execv(command, [str(command), 'start-mcp-server', '--project', str(ROOT), '--context', 'codex',
                       '--mode', 'no-onboarding', '--mode', 'no-memories', '--agent-interface', 'tools',
                       '--enable-web-dashboard', 'false', '--open-web-dashboard', 'false',
                       '--enable-gui-log-window', 'false'])


READERS = {tool.__name__: tool for tool in (list_runs, compare_runs, first_divergence, summarize_hitches)}


def query(name, *run_ids):
    """Print one reader's answer as JSON with the system Python."""
    if len(run_ids) != (name != 'list_runs'):
        raise SystemExit(f'Usage: agents.py {name}' + (' RUN_ID' if name != 'list_runs' else ''))
    try:
        print(json.dumps(READERS[name](*run_ids), indent=2))
    except (OSError, ValueError, KeyError, TypeError) as error:
        raise SystemExit(f'{name}: {error}')


if __name__ == '__main__':
    os.chdir(ROOT)
    if len(sys.argv) < 2 or sys.argv[1] not in (*READERS, 'results', 'instruments', 'serena'):
        raise SystemExit('Usage: agents.py ' + '|'.join(READERS) + ' [RUN_ID], or results|instruments|serena')
    if sys.argv[1] in READERS:
        sys.path.insert(0, str(ROOT / 'macOS/Tests'))
        query(*sys.argv[1:])
        raise SystemExit
    if sys.argv[1] == 'serena':
        serena()
    if sys.argv[1] == 'results':
        from mcp.server.mcpserver import MCPServer
    else:
        from mcp.server.fastmcp import FastMCP as MCPServer
    sys.path.insert(0, str(ROOT / 'macOS/Tests'))
    groups = dict(results=list(READERS.values()),
                  instruments=[analyze_time, analyze_allocations])
    server = MCPServer('Cartello ' + sys.argv[1])
    for tool in groups[sys.argv[1]]:
        server.tool()(tool)
    server.run()
