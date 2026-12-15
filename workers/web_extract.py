"""Extract article markdown and captioned candidates from a saved page or a public article."""
import argparse
import asyncio
import json
from pathlib import Path
from urllib.parse import urljoin, urlparse
import urllib.request

from bs4 import BeautifulSoup
try:
    import trafilatura
except ImportError:
    trafilatura = None


def extract(html, url):
    soup = BeautifulSoup(html, "html.parser")
    for tag in soup.select("nav,script,style,footer,aside,form"):
        tag.decompose()
    article = soup.find("article") or soup.find("main") or soup
    if trafilatura is not None:
        text = trafilatura.extract(str(article), output_format="markdown", include_links=True, url=url) or article.get_text(" ", strip=True)
    else:
        text = "\n\n".join(p.get_text(" ", strip=True) for p in article.find_all(["h1", "h2", "h3", "p", "li"]) if p.get_text(strip=True)) or article.get_text(" ", strip=True)
    images, seen = [], set()
    for img in article.find_all("img"):
        raw = img.get("data-src") or img.get("src")
        if not raw:
            continue
        src = urljoin(url, raw)
        if urlparse(src).scheme not in ("http", "https") or src in seen:
            continue
        seen.add(src)
        figure = img.find_parent("figure")
        caption = figure.find("figcaption") if figure else None
        title = caption.get_text(" ", strip=True) if caption else img.get("alt", "")
        near = (figure or img).find_previous_sibling("p")
        context = " ".join([title, near.get_text(" ", strip=True)[:400] if near else ""]).strip()
        images.append(dict(hd_url=src, thumb_url=src, page_url=url, title=title,
                           context_text=context, source="article"))
    return {"url": url, "markdown": text, "images": images}


async def fetch(url):
    if urlparse(url).scheme not in ("http", "https"):
        raise ValueError("Expected HTTP(S)")
    try:
        from crawl4ai import AsyncWebCrawler, BrowserConfig, CrawlerRunConfig
        async with AsyncWebCrawler(config=BrowserConfig(headless=True)) as crawler:
            result = await crawler.arun(url=url, config=CrawlerRunConfig(page_timeout=30000))
            if result.success and result.html:
                return result.html
    except Exception:
        pass
    req = urllib.request.Request(
        url,
        headers={
            "User-Agent": "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36",
            "Accept": "text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8",
        },
    )
    with urllib.request.urlopen(req, timeout=20) as resp:
        raw = resp.read(8_000_000)
        return raw.decode("utf-8", errors="replace")


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--url", required=True)
    parser.add_argument("--html", type=Path, help="Use a saved HTML file offline")
    parser.add_argument("--out", type=Path, required=True)
    args = parser.parse_args()
    html = args.html.read_text(encoding="utf-8-sig") if args.html else asyncio.run(fetch(args.url))
    result = extract(html, args.url)
    args.out.parent.mkdir(parents=True, exist_ok=True)
    args.out.write_text(json.dumps(result, ensure_ascii=False, indent=2), encoding="utf-8")
    args.out.with_suffix(".md").write_text(result["markdown"], encoding="utf-8")
