# CineCore v0.10.0 · stable

## Điểm chính

- Factory intake nhận ý tưởng, kịch bản, audio, footage hoặc folder và tạo creative seed,
  source budget, audio route và các gate tiếp theo.
- Production sound tách voice, scene dialogue, diegetic texture, music, SFX và room tone.
  Music là tùy chọn. Source premix phải được audition trước khi giữ.
- `quality-loop` chạy render → critic → bounded repair theo low/medium/high.
- Text/GFX là lớp editorial tùy chọn. Không tự thêm phụ đề. Text mặc định là overlay và
  cần `editorial_reason`, word events, safe area, contrast và motion reason.
- MCP Studio portable, skill độc lập cho Codex, Antigravity và Claude, cùng fallback khi
  binary hoặc worker không nằm trong checkout.
- Audit ngoài đã đọc HyperFrames, GSAP, Anime.js và Remotion. Chỉ pattern frame clock,
  seekable timeline, locale-aware split và token grouping được đưa vào High adapter.

## Cài lần đầu

Người mới nên đọc [`START_HERE.vi.md`](START_HERE.vi.md) hoặc
[`START_HERE.md`](START_HERE.md). Prompt cài đặt đầy đủ nằm ở
[`BEGINNER_INSTALL_PROMPT.vi.md`](BEGINNER_INSTALL_PROMPT.vi.md).

Lệnh tối thiểu:

```bash
git clone https://github.com/bababyVN/CineCore.git
cd CineCore
python tools/install.py --python-venv
python tools/install.py --install-base
python tools/install.py --build
```

Sau đó dùng `bin/cinecore` trên macOS/Linux hoặc `bin\\cinecore.cmd` trên Windows.

## Dựng video từ kịch bản không có source

Agent có thể bắt đầu bằng kịch bản. Nó sẽ hỏi bằng ngôn ngữ đời thường về ý đồ,
quyền tìm nguồn công khai và giọng đọc. Khi được phép, nó tìm candidate, kiểm tra trim
thật và quyền sử dụng. Khi chưa có voice, nó đề nghị bản thu hoặc voice local được phép.
Các beat thiếu nguồn, quyền hoặc voice vẫn hiển thị `REVIEW` để người dùng biết chính xác
cần bổ sung gì.

## Kiểm chứng của bản này

- 106 Python tests passed.
- Node MCP syntax check passed.
- GNU Rust debug check và release build passed trên Windows không có MSVC `link.exe`.
- CLI creative-layer smoke và portable MCP JSON-RPC smoke passed.
- Caption layer không có `captions_allowed=true` bị chặn ở `REVIEW`.

## Giới hạn cần biết

Không có gate tự động nào thay người xem/nghe thật trong việc chấm cảm xúc, diễn xuất,
nhịp mỉa mai, gu chữ hoặc độ tự nhiên của production mix. Source và model có bản quyền
vẫn cần quyền rõ ràng. Bản stable không hứa mọi video sẽ tự động thành kiệt tác.
