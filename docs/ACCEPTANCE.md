# CineCore 0.10.0 acceptance

## Đã kiểm tra an toàn

- cargo check workspace với locked dependencies và all targets.
- 84 Rust tests thuần metadata trong Studio, IR, Solver và Critic.
- 4 Python tests cho catalog SQLite, provider giả lập, giới hạn request, URL an toàn và policy model.
- Studio CLI/MCP contract trên thư mục tạm có Unicode, revision ổn định, stale solved, rights hold, offline discovery và plan profile.
- node --check cho MCP Studio.

Các kiểm tra này không mở video/audio, không render, không tải model và không gọi provider thật. Không dùng chúng để tuyên bố chất lượng studio.

## Cổng sản phẩm

1. Script clock và style anchors hợp lệ.
2. Mỗi action có observation đúng source time và trim.
3. Beat cần hành động hoặc diễn xuất dùng video động.
4. Cause và reaction không đảo source order.
5. Claim có nguồn độc lập, đơn vị đúng và causal link khi khai báo.
6. Voice có word clock, identity, accent và pronunciation review.
7. Music và SFX có measurement, quyền, onset và vùng bảo vệ.
8. Release bắt buộc local source và SHA-256. Tệp đổi sẽ chặn export.
9. Rights Unknown hoặc Denied và asset chưa materialize chặn bản xuất cuối.

## Chưa được khẳng định

Chưa có bằng chứng tự động rằng mọi chủ đề, thể loại, giọng tiếng Việt, model local hay nguồn Internet sẽ tạo ra kiệt tác. Chất lượng còn phụ thuộc kịch bản, nguồn thật, model, GPU, mix, font, codec và duyệt của người dùng hoặc agent.
