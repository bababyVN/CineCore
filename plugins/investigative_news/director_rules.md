# Director Rules — Investigative News Report
1. **Documentary Scope Isolation:** Use `required_scope: "real_news"` whenever narrating real statistics, police raids, or geopolitical context.
2. **Zero-Download Virtual Index First:** Run `virtual-search` to read metadata/transcripts cleanly before `virtual-materialize` downloads selected clips.
3. **Avoid Studio Anchors on B-Roll:** Reject unrelated anchor talking heads on narration beats unless marked `tier: "quote"`.
