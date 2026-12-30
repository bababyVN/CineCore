# Agent Reach trong CineCore

`agent-reach` là lớp tiếp cận nguồn cục bộ tùy chọn. Nó cung cấp registry kênh,
search, metadata, transcript/subtitle, cache, resume và lỗi có mã. CineCore vẫn
giữ ba việc quyết định cuối là xem đúng khung hình, chọn trim và kiểm tra quyền.

## Luồng được dùng

1. Agent Reach tìm nhiều kênh bằng JSON envelope `ok`, `result`, `error`, `hint`.
2. CineCore ghi lại provider, query revision, request count, cache hit/miss và
   các URL ứng viên.
3. Transcript chỉ là chìa khóa tìm khoảng thời gian. Nó không chứng minh nhân
   vật, hành động, ánh sáng hay chất lượng hình.
4. CineCore tải từng nguồn đã được người dùng cho phép, chạy `inspect-clip`,
   rồi mới ghi witness exact trim.
5. Rights vẫn mang trạng thái `unknown` nếu chưa có căn cứ riêng cho nguồn đó.
   Workprint do người dùng cho phép dùng biến đổi không phải là bảo đảm pháp lý.

Adapter tùy chọn nằm ở `workers/agent_reach_adapter.py`. Nó chỉ gọi executable
cục bộ `agent-reach`, không gọi Agent Reach Cloud, không gửi media, cookie hay
credential và cache kết quả tối đa 24 giờ.

## Mỗi hành động chỉ xuất hiện một lần

Mọi mức đều kiểm tra toàn bộ bản dựng, kể cả nguồn cục bộ. Dùng cùng một
`scene_key` trong quan sát và quyết định dựng cho một hành động đã quay,
kể cả khi đổi tệp, đoạn cắt, chương hoặc nơi đăng. Ví dụ, đặt chùm chìa khóa
xuống và người đối diện nhận ra chiếc chìa khóa là hai nhịp riêng dù cùng phòng.
Nếu thiếu cảnh, tìm một hệ quả hoặc phản ứng mới. Giữ nhịp đó chờ duyệt khi
chưa tìm được bằng chứng.

Mặc định mỗi đoạn từ YouTube, TikTok,
Instagram, Facebook, X, Vimeo, Bilibili hoặc URL nền tảng tương tự phải dài từ
1 đến 10 giây và trung bình các đoạn công khai phải không quá 5 giây. Một clip
nguồn có thể cung cấp nhiều đoạn, nhưng các đoạn đó không được liền nhau, không
được nối hoặc chồng source time và không được lấy trọn file nguồn đã quan sát.
Ghi URL gốc, `public_source=true`, `reuse_origin` chung cho các bản đăng lại
và `source_origin_us` nếu tệp chỉ chứa một phần video gốc. Renderer đo độ dài
hình của tệp, kiểm tra nguồn trước khi dựng và dò các chuỗi hình lặp trong MP4
trước khi trả kết quả, kể cả khi dùng cache. Xem `cuts_without_scene_key` trong
`decisions.json`. Tự soát cảnh ngắn, khác góc, cắt khung hoặc đổi tốc độ.
Không cần bật cờ. Có thể đặt giới hạn chặt hơn với cấu hình sau.

```json
{
  "source_reuse_policy": {
    "enabled": true,
    "public_only": true,
    "min_seconds": 1,
    "max_seconds": 10,
    "max_average_seconds": 5,
    "max_consecutive_from_origin": 1
  }
}
```

Quy tắc này không làm cho việc dùng lại trở thành hợp pháp ở mọi nơi. Người
dùng vẫn chịu trách nhiệm về quyền, attribution và mục đích xuất bản. CineCore
giữ nguyên provenance để có thể thay nguồn hoặc gỡ nguồn sau này.
