# Audit vòng tự cải thiện chất lượng

## Bằng chứng đã đạt

| Yêu cầu | Bằng chứng hiện tại |
|---|---|
| Audit → render → critic → sửa → dựng lại | `quality-loop.py`, `sound-critic`, `production-mix`, report `quality-loop.json` |
| Visual critic không chấm metadata giả | `watch_critic.rs` render lại preview trước `audit_after` và rollback nếu score giảm |
| Tiếng video nguồn được audition trước khi giữ | `sound-reel-bridge`, `source_audio_candidate`, `keep_source_audio` |
| Thoại trong cảnh có bus riêng | `scene_dialogue`, duck voice-over và scene windows |
| Voice, music, SFX, room tone, silence | sáu bus trong `sound-editorial` và `production-mix` |
| Low / Medium / High có giới hạn tài nguyên | quality-loop lần lượt 1 / 3 / 6 repair pass |
| Không để proxy score che asset thiếu | `required_assets` và `REVIEW/BLOCK` là hard gate trong `quality_loop` |
| Chạy qua CLI, MCP và skill | `quality-loop`, `cinecore_quality_loop`, hai skill đồng bộ |
| MCP runtime nhiều SDK | optional dependency hỗ trợ MCP 1.x–2.x, `video_read_mcp` fallback FastMCP/MCPServer, smoke v2 trả text + JPEG + PNG và chặn traversal |
| Kiểm thử end-to-end | 106 Python tests, audio matrix 5 input paths, Rust GNU check/build, CLI/MCP/portable JSON-RPC smoke và JSON-RPC reference compare fallback |
| Picture export nhiều policy | `golden_e2e` PASS trên `top15_docu`, `tstudio_tribute` và `phephim_recap`, mỗi fixture 5 shot, 20 giây, zero gap |
| Voice và text/GFX cùng một clock | `creative-layers` trong CLI, MCP và installed-skill allowlist. PASS kiểm tra voice clock, text optional, editorial reason, word events, safe area, contrast và motion reason trước `studio-reel`. HyperFrames audit xác nhận overlay/graphics tách khỏi captions. Negative smoke chặn caption khi chưa bật `captions_allowed` |
| Chạy qua Claude, Antigravity và ChatGPT/Codex | `install-skill` smoke tạo skill độc lập cho cả ba client. Mỗi bản chạy `studio-guide`, bản Claude-installed chạy portable MCP `creative_layers` PASS |

## Chưa thể tuyên bố đạt tuyệt đối

- Critic là proxy đo được. Nó không thay thế người xem/nghe đánh giá diễn xuất,
  nhịp mỉa mai, lựa chọn cảnh và chất lượng cảm xúc.
- `creative-layers` là gate cấu trúc. Nó không tự đánh giá gu chữ, diễn xuất voice
  hay độ tự nhiên của hiệu ứng. Các quyết định đó vẫn cần listener hoặc agent đa
  phương thức.
- HyperFrames cung cấp các pattern tốt cho High adapter như seekable HTML, stable IDs,
  title-safe, fit chữ theo ink width và hard-kill layer. Đây là bằng chứng thiết kế,
  chưa phải bằng chứng rằng mọi text treatment của CineCore đã được người xem chấm là
  hay. CineCore vẫn không thêm subtitle tự động.
- Chưa có benchmark human-rated độc lập trên nhiều project thật ngoài các fixture
  offline. Ba policy export và bốn loại audio input đã có bằng chứng tự động.
- `reference-compare` hiện có thể so cả picture DNA và audio DNA với một reference,
  gồm cả drift motif lặp, nhưng score vẫn là critic proxy và chưa thay được một
  người xem/nghe thực.
- Voice cloning, separation nguồn và nhạc có bản quyền vẫn phụ thuộc asset đã
  được phép dùng. Hệ thống giữ `REVIEW` khi thiếu bằng chứng.
- Visual fixture có patch thật đã xác minh nhánh rerender, nhưng patch bị chặn
  bởi constraint. Chưa có fixture cho một reswap hợp lệ làm điểm visual tăng.

## Quy tắc tiếp tục nghiên cứu

Mọi vòng sau phải ghi baseline, thay đổi, delta đo được, tài nguyên đã dùng và
nguyên nhân dừng. Không nâng điểm bằng cách nới gate, bỏ source evidence hoặc
chồng thêm lớp âm thanh khi không có lý do biên tập.
