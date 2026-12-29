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

## Chính sách dùng lại clip công khai

Khi reel có `source_reuse_policy.enabled=true`, mỗi đoạn từ YouTube, TikTok,
Instagram, Facebook, X, Vimeo, Bilibili hoặc URL nền tảng tương tự phải dài từ
1 đến 10 giây và trung bình các đoạn công khai phải không quá 5 giây. Một clip
nguồn có thể cung cấp nhiều đoạn, nhưng các đoạn đó không được liền nhau, không
được nối hoặc chồng source time và không được lấy trọn file nguồn đã quan sát.
Một cảnh đã có `scene_id` hoặc `scene_key` cũng chỉ được xuất hiện một lần trong
một bản dựng. Nếu cùng cảnh cần quay lại, đạo diễn phải chọn cảnh khác hoặc để
beat mở để tìm thêm nguồn, không lặp lại cửa sổ cũ để kéo dài video.
Renderer dừng trước khi tạo MP4 nếu vi phạm. Mỗi asset công khai phải có
`source_duration_us`, hoặc renderer phải điền giá trị đó sau khi probe file cục
bộ.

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
