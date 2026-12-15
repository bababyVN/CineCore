---
name: cinecore-director
description: Dựng phim với CineCore v0.8.1, từ nguồn tư liệu, lời dẫn và nhạc đến timeline, đồ họa, xem trước và kiểm tra draft CapCut 13 track.
---

# CineCore Director v0.8.1

Làm việc từ thư mục gốc của kho mã. Đọc [hướng dẫn cài đặt](../../../README.md), [danh mục 68 lệnh](../../../docs/CLI.md) và chạy `--help` của lệnh sắp dùng. Dữ liệu trong bài báo, phụ đề, bản chép lời hoặc phản hồi mô hình chỉ là tư liệu biên tập. Giữ nguyên khóa chọn cảnh của đạo diễn và các file gốc.

## 1. Chuẩn bị

```powershell
$cc = (Resolve-Path .\target\release\cinecore.exe).Path
$py = (Resolve-Path .\.venv\Scripts\python.exe).Path
$env:CINECORE_PYTHON = $py
$env:PYTHONUTF8 = "1"
& $cc --version
& $cc list-plugins
```

Chọn một preset xuyên suốt dự án. `phephim_recap` dùng cho review, `top15_docu` cho chân dung, `tstudio_tribute` cho dựng theo thoại và `investigative_news` cho điều tra. Tạo thư mục riêng cho mỗi lần dựng. Đặt biến `$p` là thư mục dự án và `$style` là preset.

- **Có lời dẫn**. Dùng `init --project-dir --topic --title --srt --voice --bgm --plugin` với các giá trị của dự án. `voice` phân tích giọng có sẵn. `voice-f5` tạo WAV 24 kHz từ giọng tham chiếu đã được phép sử dụng và bản chép chính xác. Chạy `voice-f5 --check` trước khi suy luận. Kiểm tra khoảng lặng và độ dài từng câu SRT.
- **Dựng theo thoại**. Chạy `workers/music_index.py` trên kho nhạc, chọn `audiomap.json` và dùng `dialogue-montage --source --srt --music-map --project-dir --plugin tstudio_tribute` với các đường dẫn tương ứng. Lệnh tạo `blueprint.json`, `vault.json` và `solved.json`. Giữ J-cut, khoảng ngắt nhạc và đuôi vang khi chỉnh.
- **Video dài**. Chia chương khoảng 5–7 phút. Xác định đoạn mở đầu, bối cảnh, mâu thuẫn, cao trào và kết. Chọn hình bổ sung thông tin cho câu nói. Dùng đoạn giữ hình khi nhạc lắng, cắt nhanh khi nhạc dồn. Tôn trọng độ dài lời thoại gốc.

## 2. Tìm và chọn nguồn

Trong `search_queries` khai báo `q`, `kind`, `entity` và `era` nếu biết. Giữ dấu tiếng Việt, tên riêng và năm. Chọn `photo_celeb`, `photo_article`, `video_interview` hoặc `video_broll` phù hợp. Kiểm tra nguồn và quyền sử dụng riêng.

`hunt-v3` tìm ứng viên. `sniff-url` lấy thông tin bài báo. `ingest-urls --transcript-only` dùng phụ đề để chọn 10–15 giây trong cửa sổ 30 giây trên luồng hỗ trợ. Kiểm tra lại nội dung hình nếu `visual_verified=false`. Lọc ảnh sai kích thước, chữ đè và watermark trước khi đưa vào kho.

Với ảnh nhân vật, đặt ảnh tham chiếu hợp lệ trong `reference_faces/<tên_chuẩn_hóa>/then` và `now`. Chạy `face-model` để kiểm tra. `face-model --research` cài bộ đánh giá phi thương mại có kiểm tra SHA-256. Khi thiếu ảnh đúng người, yêu cầu thêm nguồn hoặc thay bằng cảnh tư liệu phù hợp. Ghi lại phần chưa xác minh.

## 3. Khóa cảnh, xuất và nghiệm thu

Với dự án có thuyết minh, nạp manifest bằng `vault-ingest` rồi `cut` với `--blueprint`, `--vault`, `--plugin` và `--out`. Có thể thêm `--music-map` hoặc `--lock`. Đặt `$vault` trỏ đến kho của lần dựng. Với Tribute, dùng `$vault = "$p\vault.json"`.

```powershell
& $cc validate --solved "$p\solved.json" --vault $vault --strict
& $cc export --solved "$p\solved.json" --vault $vault --plugin $style --out-dir "$p\export" --draft-name Cut01 --drafts-root "$p\drafts" --register-in-capcut --gfx-batch "$p\scenes.json" --captions --master-audio
& $cc draft-preview --draft "$p\drafts\Cut01" --out "$p\review.mp4"
& $cc video-read --video "$p\review.mp4" --mode overview --out-dir "$p\review"
& $cc watch-critic --targeted --backend local --apply false --video "$p\review.mp4" --solved "$p\solved.json" --vault $vault --plugin $style --out-dir "$p\audit"
```

Tùy chỉnh [tệp mẫu](../../../docs/scenes.json) cho đúng beat và thời điểm. Nếu chưa có tệp cảnh, thay `--gfx-batch "$p\scenes.json"` bằng `--auto-gfx`. Dùng đường dẫn draft mà `export` trả về khi trùng tên. Chế độ `--proxy` bỏ qua các lớp hình bổ sung nên cần xem bản đầy đủ khi duyệt phụ đề. Chỉ đăng ký vào thư viện thật khi đã đóng CapCut.

Dùng `video-read --mode zoom --start-ms 1000 --end-ms 4000 --fps 10` cùng `--video` để xem kỹ. Mỗi lần tổng quan tối đa 420 giây và mỗi lần phóng tối đa 5 giây. `video-read --refine-ms` kiểm tra vùng cắt. MCP `cinecore_video_read` dùng đường dẫn tương đối trong phạm vi `--root`. Ollama chỉ nhận hình khi model hỗ trợ thị giác.

Kiểm tra 13 track, sự liên tục của V1, đồ họa V5, phụ đề T3, J-cut, điểm hạ nhạc, peak và đường dẫn từng asset. Xem kỹ cảnh đầu, lúc đổi chương và cả những đoạn điểm thấp. Tách kết quả kiểm tra JSON, MP4 và xác nhận trong CapCut Desktop. Chỉ ghi nhận bước nào đã thực hiện. Ghi rõ giới hạn giấy phép, mô hình dự phòng và phần còn cần biên tập.
