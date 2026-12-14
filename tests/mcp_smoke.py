"""Exercise the real MCP client/server handshake, image transfer and path boundary."""
import asyncio
from pathlib import Path
import sys

from mcp import ClientSession, StdioServerParameters
from mcp.client.stdio import stdio_client


async def test(project, video):
    script = Path(__file__).resolve().parents[1] / "workers" / "video_read_mcp.py"
    config = StdioServerParameters(command=sys.executable, args=[str(script), "--root", project])
    async with stdio_client(config) as (reader, writer), ClientSession(reader, writer) as session:
        await session.initialize()
        name = "cinecore_video_read"
        assert (await session.list_tools()).tools[0].name == name
        result = await session.call_tool(name, {"video": video})
        assert not result.isError, result.content[0]
        assert [b.type for b in result.content] == ["text", "image", "image"]
        assert [b.mimeType for b in result.content[1:]] == ["image/jpeg", "image/png"]
        denied = await session.call_tool(name, {"video": "../escape.mp4"})
        assert denied.isError
        print("PASS MCP stdio handshake, two images, project path confinement")


if __name__ == "__main__":
    asyncio.run(test(*sys.argv[1:]))
