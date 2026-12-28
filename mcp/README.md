# CineCore MCP

CineCore 0.10.0 chạy giao thức MCP qua stdio bằng Node.js, không cần cài gói npm. Dùng `cinecore_doctor` để kiểm tra `mcp.profile` của kết nối thật.

| Hồ sơ | Công cụ |
| --- | --- |
| `plan` | Lập kế hoạch, kiểm tra, tìm trong catalog SQLite ngoại tuyến. Không tải mạng, không giải mã media. |
| `studio` | Thêm tìm metadata công khai khi cho phép, media-index, nhập clip, kiểm tra đoạn phim và xuất qua cổng Studio. Đây là cấu hình do trình cài mới tạo. |
| `all` | Thêm các công cụ cũ, gồm những công cụ có thể chạy ngoài quy trình Studio. Máy chủ chạy trực tiếp không đặt biến môi trường vẫn dùng hồ sơ này để tương thích. |

## Kết nối với agent

Chạy `python tools/install.py --mcp-mode studio` trong checkout đã cài. Nạp phần `mcpServers.cinecore` từ `cinecore-mcp.json` vào cấu hình MCP của ứng dụng rồi kết nối lại. Lệnh này tạo cấu hình cục bộ, không tự thay đổi cài đặt của ứng dụng. Bỏ cờ `--mcp-mode` để giữ hồ sơ cũ. Đặt `CINECORE_BIN` nếu cần chỉ rõ binary. Tiến trình mặc định loại khóa API OpenAI và Gemini khỏi môi trường con.

## Quy trình tìm nguồn

1. Dùng `cinecore_studio_init` cho dự án mới. Chạy `cinecore_studio_plan` và đọc `folder`, `media_mix`, `queue.json`, `video-queries.json`. Số truy vấn dự kiến khác số yêu cầu web đã chạy.
2. Đăng ký phim người dùng cấp qua `cinecore_studio_acquire` với `local_dir`. Nếu cần thêm phim và được phép, gọi `cinecore_studio_discover` với `online=true` trên danh sách từ khóa công khai đã duyệt. Với dự án dài, đặt `sweep=true` và `max_requests` để đi hết danh sách theo batch. Đọc `requests`, `pending`, lỗi nhà cung cấp, thống kê theo chương và `next_offset`.
3. Chọn từng ứng viên có căn cứ quyền trong `video_queue`. Dùng `cinecore_studio_acquire` với `online=true`, `discovery`, `picks` và `out_dir` mới. Xem `receipt.json`. Không tính URL như video đã tải.
4. Thêm đường dẫn lô tương đối vào `footage_batches`. Dùng `cinecore_inspect_clip` khi được phép, đọc dải khung hình, xác minh đoạn gốc rồi ghi nhận xét đúng mốc. Xem [hướng dẫn dữ liệu](../docs/FOOTAGE.md).
5. Lập kế hoạch lại và chạy `cinecore_studio_check` với `solved` mới nhất. `REVIEW` và `BLOCK` trả lý do có cấu trúc và giữ cổng xuất đóng. Không xuất slideshow bằng công cụ khác để thay thế.

Agent cần quyền đọc và ghi tệp dự án để duyệt truy vấn, quyền sử dụng và quan sát. MCP không tự xác nhận nội dung hình ảnh.
