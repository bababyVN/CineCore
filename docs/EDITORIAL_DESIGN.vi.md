# Dựng theo câu thoại và bằng chứng hình ảnh

[Thư mục mẫu](../examples/agent_offline/agent/START.md) dùng hai cảnh giả. Cảnh 1 có mốc từ và hành động. Cảnh 2 thiếu hình chìa khóa, nên dự án bị chặn và chỉ có một truy vấn cần tìm.

## Tạo thư mục cho agent

Chạy từ gốc CineCore. Mỗi lần chọn tên thư mục mới. Các lệnh dưới đây chỉ lập kế hoạch.

```powershell
.\target\release\cinecore.exe edit-plan --blueprint blueprint.json --agent-dir agent-script
.\target\release\cinecore.exe edit-plan --solved solved.json --vault vault.json --cartridge plugins/top15_docu/cartridge.toml --agent-dir agent-cut --strict
```

Có thể thêm `--manifest sources.json` khi dùng vault, `--recording-ms` nếu biết thời lượng bản thu, `--hunt-index` để nối kết quả đã tìm qua ID cảnh. `--strict` trả lỗi sau khi ghi báo cáo nếu có mục bị chặn hoặc cần duyệt. Bỏ `--agent-dir` để nhận báo cáo JSON đầy đủ. MCP có `cinecore_agent_folder` và `cinecore_edit_plan`.

- START.md được ghi cuối. Nếu thiếu, bỏ qua bản đang viết dở.
- project.json chứa lỗi toàn dự án và tối đa năm việc đầu. queue.json giữ toàn bộ thứ tự xử lý. Đọc từng beats/<id>.json theo nhu cầu.
- search.json bỏ qua cảnh đã khóa nguồn, đồ họa và cảnh có lựa chọn phù hợp theo dữ liệu hiện có. Nếu chưa có vault, đây là dự kiến nhu cầu. Kiểm tra từ khóa và thông tin riêng tư trước khi gửi ra ngoài.
- sound.json và graphics.json được lập khi có timeline đã chọn, vault và cartridge. Đây là đề xuất chưa đo nhịp bản nhạc, chưa nghe phối âm và chưa duyệt hình. Khi thiếu dữ liệu vẫn cần xử lý các lỗi trong project.json trước.
- Khi giải timeline, kiểm tra cả tệp `*.editorial.json`. Chế độ produce có `--editorial-strict` để dừng khi còn cảnh cần duyệt.
- Nút `Legacy 1-Click Produce` trong UI vẫn chạy pipeline cũ. Với nguồn và cổng Studio, dùng `studio-init` → `studio-plan` → `studio-route` → `studio-check` → `studio-export`.

## Điều khiển một cảnh

```text
[ROLE: detail] [SHOW: passport] [AVOID: logo] [SYNC: thu => passport handover] Họ thu hộ chiếu.
```

Trong JSON, direction.sync có phrase, event, lead_ms và occurrence (đếm từ 1 nếu lặp từ). lead_ms dương cho hành động xuất hiện sớm. Đồng hồ từ lấy từ words của bản thu. Không nội suy khi thiếu mốc bắt buộc.

Mỗi quan sát cần label, source và at_ms nếu là sự kiện. Dùng nguồn editor khi đã xác nhận hoặc detector với confidence từ 0,8 đến 1. Trong sources.json, sources[].observations tính từ đầu tệp nguồn. Trong vault.json, atoms[].observations tính từ đầu đoạn. Ví dụ dưới đây dành cho vault.

```json
{"label":"passport handover","at_ms":1950,"source":"editor"}
```

Quan sát do biên tập viên nhập phải phản ánh nội dung thật. Điểm tương đồng, lời kể hay tiêu đề không đủ xác thực. Thiếu nhãn cấm cũng không chứng minh vật thể đó vắng mặt.

## Tìm nguồn theo đợt

Tạo thư mục không phát sinh truy vấn mạng. Khi được phép, công cụ MCP cinecore_hunt nhận search_plan, out_index, max_queries và query_offset. CLI tương ứng là hunt-v3 --search-plan với --out-index, --max-queries và --query-offset. Mặc định mỗi đợt tối đa 12 truy vấn, tăng offset cho đợt sau. Dùng chỉ mục riêng từng đợt. Chế độ search_plan mặc định chỉ tìm nguồn. Kết quả mạng phụ thuộc nhà cung cấp, quyền truy cập và chất lượng dữ liệu.

Khi lấy đoạn, hệ thống thăm dò một số cửa sổ thời gian. Ít nhất hai mẫu kề nhau phải vượt ngưỡng tương đồng. Mốc phụ đề chỉ hỗ trợ định vị. Sau khi nhập kho, đối chiếu âm thanh, lời nói, nhân vật và hành động trên chính khoảng được chọn. Kiểm tra danh tính, thời điểm và quyền sử dụng rồi mới gỡ nhãn internet_unverified trong nguồn và cập nhật kho. Chỉ mục cũ thiếu beat_<id> sẽ không tự ghép vào cảnh.

## Quan hệ giữa cảnh và nhịp phản ứng

Dùng `[ROLE: reaction] [CAUSE: 3]` để nối phản ứng với beat có ID 3 đứng trước. Thiếu ID hoặc trỏ tới tương lai sẽ chặn kế hoạch. Với cách kể trực tiếp, nếu hai đoạn có chung nguồn, hệ thống so thời gian gốc sau khi cắt. Đoạn phản ứng bắt đầu trước khi nguyên nhân kết thúc sẽ bị chặn. Nếu thiếu CAUSE, liên kết tự suy từ hành động hoặc thoại gần đó chỉ là gợi ý. Xem `cause_id`, `inferred_cause` và `continuity` trong JSON. Cùng cảnh và đúng thứ tự vẫn chưa chứng minh được quan hệ nhân quả.

Khi phân tích tệp cục bộ, cảnh CU/MS sạch có thể lấy thêm tối đa 8 mẫu bằng mô hình cục bộ. `reading.performance` cần hai mẫu cùng nhãn trước và hai mẫu cùng nhãn sau thay đổi trong cùng cỡ khung. `change_at_ms` tính từ đầu đoạn nguồn, không phải thời gian trên bản dựng. Nhãn chỉ mô tả dấu hiệu thị giác, không xác minh danh tính hay nội tâm. Mặc định thử giữ 300 ms sau thay đổi, 550 ms với nhịp trầm, và 100 ms sau mẫu xác nhận. Các ngưỡng này là quy tắc dựng chưa hiệu chuẩn. Chỉ dùng để phân hạng và báo duyệt, không thay yêu cầu SHOW hoặc SYNC. Khi có phản ứng trầm rõ, hạn chế nhạc và điểm nhấn kế tiếp nếu quá sát. Không can thiệp bản âm thanh đã trộn.

## Hạn mức tài khoản

Ưu tiên xử lý cục bộ và chỉ chuyển ca khó cho agent khi đáng chi phí. Không có bộ đo quota của agent bên ngoài. Lệnh tạo thư mục gọi 0 mô hình đám mây. Máy chủ MCP mặc định loại khóa OpenAI và Gemini khỏi môi trường tiến trình con và chọn local cho produce. Không bật CINECORE_ALLOW_CLOUD_AI=1 nếu cần giữ chế độ này. Chạy CLI riêng, lượt chat của agent, nhà cung cấp tìm kiếm và xử lý GPU có chi phí riêng. Không suy ra mức tiêu tài khoản từ số byte hay số cảnh.
