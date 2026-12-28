"""Exercise the real MCP client/server handshake, image transfer and path boundary."""
import asyncio
from pathlib import Path
import sys

from mcp import ClientSession, StdioServerParameters
from mcp.client.stdio import stdio_client


async def run_smoke(project, video):
    script = Path(__file__).resolve().parents[1] / "workers" / "video_read_mcp.py"
    config = StdioServerParameters(command=sys.executable, args=[str(script), "--root", project])
    async with stdio_client(config) as (reader, writer), ClientSession(reader, writer) as session:
        await session.initialize()
        name = "cinecore_video_read"
        assert (await session.list_tools()).tools[0].name == name
        result = await session.call_tool(name, {"video": video})
        is_error = getattr(result, "isError", getattr(result, "is_error", False))
        assert not is_error, result.content[0]
        assert [b.type for b in result.content] == ["text", "image", "image"]
        mime_types = [getattr(b, "mimeType", getattr(b, "mime_type", None)) for b in result.content[1:]]
        assert mime_types == ["image/jpeg", "image/png"]
        denied = await session.call_tool(name, {"video": "../escape.mp4"})
        assert getattr(denied, "isError", getattr(denied, "is_error", False))
        print("PASS MCP stdio handshake, two images, project path confinement")


if __name__ == "__main__":
    asyncio.run(run_smoke(*sys.argv[1:]))
