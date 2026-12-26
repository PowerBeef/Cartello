"""Exercise the actual configured local MCP transports, without contacting cloud hosts."""
import asyncio
from pathlib import Path
import sys
import tomllib

from mcp import ClientSession, StdioServerParameters
from mcp.client.stdio import stdio_client

ROOT = Path(__file__).resolve().parents[2]


async def check(name, config):
    params = StdioServerParameters(command=config['command'], args=config['args'], cwd=ROOT)
    async with stdio_client(params) as streams, ClientSession(*streams) as client:
        await client.initialize()
        available = {t.name for t in (await client.list_tools()).tools}
        if not set(config['enabled_tools']) <= available:
            raise ValueError(f'{name} tools missing: {available}')
        print(name, 'initialized', flush=True)

        async def invoke(tool, **args):
            result = await client.call_tool(tool, args)
            text = result.content[0].text if result.content else ''
            if getattr(result, "is_error", getattr(result, "isError", True)) or 'Error executing tool' in text:
                raise RuntimeError(text[:300])
            print(tool, text[:140], flush=True)
            return text

        if name == 'serena':
            for source, expected in [('src/device/pif.rs', 'read_mem'), ('parallel-rdp/interface.cpp', 'rdp_update_screen')]:
                text = await invoke('get_symbols_overview', relative_path=source)
                if expected not in text:
                    raise ValueError(f'No symbol {expected} for {source}')
        elif name == 'results':
            await invoke('list_runs')
            if len(sys.argv) > 1:
                tool = 'first_divergence' if sys.argv[1].startswith('ares-') else 'compare_runs'
                await invoke(tool, run_id=sys.argv[1])
            if len(sys.argv) > 2:
                await invoke('summarize_hitches', run_id=sys.argv[2])
        elif len(sys.argv) > 2:
            report = await invoke('analyze_time', run_id=sys.argv[2])
            if 'rdp_' not in report and 'scanout' not in report:
                raise ValueError('Time trace did not resolve renderer symbols')


async def main():
    config = tomllib.loads((ROOT / '.codex/config.toml').read_text())
    for server, settings in config['mcp_servers'].items():
        if settings.get('enabled', True) and 'command' in settings:
            await asyncio.wait_for(check(server.removeprefix('cartello-'), settings), timeout=120)


if __name__ == '__main__':
    asyncio.run(main())
