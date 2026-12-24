"""Read-only MCP tools. Only the two local synthetic runners produce accepted IDs."""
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
    for area, name in (('results', 'check.json'), ('traces', 'diagnostic.json')):
        for path in (LAB / area).glob('*/' + name):
            run_id = path.parent.name
            if ID.fullmatch(run_id) and path.resolve() == path:
                runs.append((path.stat().st_mtime, run_id))
    return [run_id for _, run_id in sorted(runs, reverse=True)[:50]]


def first_divergence(run_id: str) -> dict:
    """Report the first differing image stage and field, if any."""
    data = json.loads(read('results', run_id, 'check.json'))['divergence']
    if data is None:
        return {'match': True}
    if data['stage'] not in ('vi', 'final'):
        raise ValueError('Unknown stage')
    return dict(match=False, stage=data['stage'], field=int(data['field']))


def compare_runs(run_id: str) -> dict:
    """Revalidate a completed comparison and summarize CPU spread in microseconds per field."""
    import duckdb
    from compare_runs import summarize_pairs
    data = json.loads(read('results', run_id, 'summary.json'))
    rows = [json.loads(row) for row in read('results', run_id, 'rows.jsonl').splitlines()]
    meta = json.loads(read('results', run_id, 'manifest.json'))
    if not first_divergence(run_id)['match'] or meta['workload'] != rows[0]['workload']:
        raise ValueError('Image or manifest mismatch')
    if 'pairs' in meta and (2 * meta['pairs'] != len(rows) or meta['threshold_pct'] != data['threshold_pct']):
        raise ValueError('Unfinished or mismatched plan')
    report = summarize_pairs(rows, float(data['threshold_pct']))
    if data != report:
        raise ValueError('Summary does not match rows')
    with duckdb.connect(config={'enable_external_access': False}) as db:
        db.execute('CREATE TABLE samples(side VARCHAR, cpu DOUBLE)')
        db.executemany('INSERT INTO samples VALUES (?, ?)', [(r['side'], r['cpu_us_per_field']) for r in rows])
        report['cpu_range_us'] = db.execute(
            'SELECT side, min(cpu), max(cpu) FROM samples GROUP BY side ORDER BY side').fetchall()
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


if __name__ == '__main__':
    os.chdir(ROOT)
    if sys.argv[1] == 'serena':
        serena()
    if sys.argv[1] == 'results':
        from mcp.server.mcpserver import MCPServer
    else:
        from mcp.server.fastmcp import FastMCP as MCPServer
    sys.path.insert(0, str(ROOT / 'macOS/Tests'))
    groups = dict(results=[list_runs, compare_runs, first_divergence, summarize_hitches],
                  instruments=[analyze_time, analyze_allocations])
    server = MCPServer('Cartello ' + sys.argv[1])
    for tool in groups[sys.argv[1]]:
        server.tool()(tool)
    server.run()
