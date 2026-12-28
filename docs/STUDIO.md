# CineCore Studio contract

## Vai trò

Agent chốt intent, giới hạn phong cách, câu thoại, mốc đổi thể loại, nguồn được phép và các ca phải duyệt. CineCore chọn trong tập ứng viên đã có quan sát, đặt trim theo đồng hồ gốc, tính điểm cắt, nhạc và SFX. Nó trả về PASS, REVIEW hoặc BLOCK.

## Evidence

Caption, transcript, embedding, tiêu đề hoặc score không chứng minh sự kiện trong khung hình. Cảnh hành động cần VisualObservation có mốc, source và khoảng bao phủ trim. Diễn xuất cần Witness hoặc StorySample đủ chuỗi ổn định. Cảnh phản ứng cần cause beat trước đó và không được đảo trật tự source.

Claim phải gắn với đúng câu bằng claim_bindings nếu câu là paraphrase. Causal claim cần citation nói rõ liên hệ nguyên nhân. Đơn vị được quy đổi với phân biệt bit/byte và SI/binary. Nguồn syndicated chỉ tính một publisher gốc.

## Rights

Unknown, Denied hoặc thiếu basis không được dùng trong PASS. Approved chỉ hợp lệ với reviewer user hoặc agent. Asset phải có SHA-256 trước release. Cùng một URI không được có hai provenance hoặc rights record mâu thuẫn.

## Sound

Voice dùng clock từ word timings. Identity, accent và pronunciation đứng trước emotion. Music map phải bao phủ đoạn dùng và có LUFS/peak, phrase, downbeat, energy và hard stop. Mỗi beat chỉ nhận nhạc khi mood hợp hoặc khoảng lặng có chủ đích. SFX phải có event quan sát, onset, duration và khoảng bảo vệ từ thoại.

## Discovery

research.json chỉ là kế hoạch. studio-discover có thể dùng catalog offline hoặc provider công khai khi --online. Provider lỗi được ghi vào provider_errors. Mọi candidate là unchecked và auto_approved=0. Agent hoặc người dùng phải duyệt URL, đoạn gốc, đúng trim và quyền.

## Routing

Sau `studio-plan`, chạy `cinecore studio-route --report PLAN/report.json --escalation-mode xhigh --out PLAN/adaptive-routing.json`. Lệnh này chỉ tạo queue mode và ước tính context. Nó không đổi cảnh, không duyệt quyền và không xuất bản. `studio-export` vẫn là cổng cuối.

## Release

studio-check --solved lập lại toàn bộ kế hoạch rồi so sánh JSON serialize chính xác. studio-export kiểm tra SHA, nguồn local, duration, audio stream, cue và graphic. Nó không tự thay asset, không lặp nhạc ngắn, không lấp khoảng trống bằng audio tổng hợp. Nếu một beat chờ quyền, các beat khác có thể tiếp tục nhưng export cuối bị chặn.

Khi có reference đáng tin, chạy `reference-compare` sau mỗi render có ý nghĩa. Cổng này so cả picture DNA và audio DNA rồi trả recommendation có thứ tự ưu tiên. `REVIEW` giữ workprint ở vòng sửa, kể cả score tổng đang cao. Chỉ promote sau khi không còn recommendation actionable.

Trong Director Studio, nút xuất tự nhận timeline Studio và đổi thành `Studio Export (gated)`. Nút `Build CapCut + XML (legacy)` bị khóa trong project Studio để tránh bỏ qua cổng kiểm duyệt. Đường dẫn xuất tương đối được đặt bên trong thư mục project và luôn yêu cầu thư mục mới.

## Giới hạn

Không có hệ thống tự động nào đảm bảo kiệt tác, hiểu toàn bộ Internet hay thay thế đạo diễn. Chất lượng phụ thuộc kịch bản, bằng chứng, nguồn hợp pháp, model local, GPU, mix, font, codec và duyệt thật. CineCore được thiết kế để loại bỏ ghép bừa và làm rõ điểm chưa biết.
