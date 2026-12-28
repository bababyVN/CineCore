# Năm mode sản xuất CineCore

Mode là giới hạn nỗ lực tìm kiếm và duyệt của agent. Mọi mode dùng chung quy tắc chọn cảnh, trọng số cảm xúc, mốc lời và khoảng giữ nhịp. Chỉ số ứng viên, số vòng nghiên cứu, phương án so sánh và quota duyệt thay đổi. Mọi mode vẫn phải giữ bằng chứng cảnh, provenance, quyền nguồn và chặn export khi còn beat chưa được giải quyết.

## Max

Dùng cho nghiên cứu chưa giải quyết hoặc thử nghiệm một lần khi mỗi beat khó có giá trị thông tin rõ ràng. Mục tiêu tham khảo cho video 30 phút là 96 triệu token, giới hạn mềm 160 triệu, với 32 ứng viên mỗi beat và sáu vòng nghiên cứu/phản biện. Đây là ngân sách hữu hạn, không phải token vô hạn. Max luôn cần agent hoặc người dùng duyệt cuối.

## XHigh

Dùng cho phim flagship sau khi đã quét và lập chỉ mục cục bộ. Mục tiêu tham khảo là 48 triệu token, giới hạn mềm 80 triệu, với 18 ứng viên mỗi beat và bốn vòng nghiên cứu/phản biện. XHigh chỉ chi thêm context cho beat khó qua định tuyến thích ứng và luôn giữ cổng duyệt cuối.

## High

Dùng cho phim mẫu, video chủ lực hoặc ca cần nhiều cách kể. Agent được phép mở rộng nghiên cứu, giữ nhiều ứng viên, tạo các phương án dựng và chạy nhiều vòng phản biện. Mục tiêu ngữ cảnh tham khảo cho video 30 phút là 24 triệu token, giới hạn mềm 40 triệu. Cảnh có diễn xuất hoặc phản ứng dùng cùng quy tắc giữ nhịp đo được như Medium.

## Medium

Đây là mode mặc định và là lựa chọn có ROI chất lượng trên token tốt nhất cho một cá nhân có trình độ. Agent chỉ gửi các tóm tắt cảnh, bảng bằng chứng và ứng viên đã lọc vào model. Nó giữ hai vòng nghiên cứu, hai vòng phản biện và một nhóm ứng viên vừa đủ. Mục tiêu ngữ cảnh tham khảo cho video 30 phút là 6 triệu token, giới hạn mềm 10 triệu.

Medium ưu tiên cảm xúc sau khi đã khóa đúng nội dung. Với cảnh không có action lock, hình có thể dẫn hoặc lưu lại tối đa khoảng 0,9 giây để ánh mắt, phản ứng và nhịp diễn xuất được đăng ký. Cảnh có sự kiện, con số, câu trích dẫn hoặc lời thoại đồng bộ vẫn giữ mốc cứng.

## Low

Dùng cho sản xuất hàng loạt. CineCore dùng chỉ mục cục bộ, truy vấn ngắn, ba ứng viên mỗi beat và một vòng phản biện. Mục tiêu ngữ cảnh tham khảo cho video 30 phút là 1,2 triệu token, giới hạn mềm 2 triệu. Khi thiếu bằng chứng, hệ thống đánh dấu và bỏ qua ca đó, không tự chèn cảnh không có cơ sở.

## Pass timing cảm xúc

`quality-loop` dùng cùng mode resource với agent. Low cho phép một vòng sửa,
Medium tối đa ba vòng, High tối đa sáu vòng. Mỗi vòng chỉ gửi lại báo cáo đo
được và policy JSON, không gửi lại toàn bộ footage hay transcript. Nếu chưa đạt
hoặc thiếu asset, kết quả vẫn là `REVIEW`.

Sau khi chọn cảnh, CineCore chạy pass timing cục bộ. Pass chỉ dùng `post_pause_ms` khi lời đã có word clock hợp lệ và còn khoảng im lặng đo được ở cuối câu. Các beat có action sync, quote, bằng chứng, nguồn bắt buộc, cause/effect hoặc graphic được khóa. J-cut mới chỉ được ghi nhận từ nguồn đã có cửa sổ âm thanh được duyệt, không tự đoán từ nội dung chữ.

## Chọn model

Không nên đưa toàn bộ video hoặc audio thô vào model từ xa. Local ASR, shot scan, embedding, audio features và kiểm tra frame làm trước. Model từ xa chỉ nhận brief, transcript, bảng cảnh và contact sheet cần thiết.

- XHigh dùng model frontier mạnh nhất cho beat khó sau khi local đã lọc. Max chỉ gọi thêm model hoặc vòng nghiên cứu khi báo cáo cho thấy giá trị thông tin dự kiến cao. Có thể dùng Gemini cho nghiên cứu ngữ cảnh dài, Claude cho cấu trúc và sắc thái kịch bản, hoặc ChatGPT nếu agent cần tích hợp công cụ và hồ sơ dự án. Không cần gọi cả ba ở mọi beat.
- High dùng model frontier mạnh nhất cho vai trò đạo diễn và phản biện. Không cần gọi cả ba ở mọi beat.
- Medium dùng một model frontier cân bằng làm đạo diễn chính. Chọn một nhà cung cấp duy nhất cho mỗi dự án để tránh lặp context. Với CineCore hiện tại, ưu tiên model có long-context và đọc ảnh tĩnh tốt. Gemini hoặc Claude phù hợp cho brief nghiên cứu và sắc thái. ChatGPT phù hợp khi cần điều phối agent, schema và tool calls.
- Low dùng model local hoặc model rẻ cho phân loại và xếp hạng. Chỉ nâng một beat khó lên Medium hoặc High khi local confidence thấp.

Các con số trên là ngân sách lập kế hoạch, không phải cam kết hóa đơn của một nhà cung cấp. Cần theo dõi riêng cached input, uncached input và output. Một phiên có tổng context lớn vẫn có thể có lượng token mới và chi phí thấp hơn nhiều.

## Lệnh

```text
cinecore studio-modes
cinecore studio-init --project-dir PROJECT --genre film_analysis --intent "..." --mode medium
```

Report của `studio-plan` ghi lại `mode` và `mode_policy` để agent biết vì sao một ứng viên bị giới hạn.

Video so sánh đi kèm dùng một ca Lines of Power đã khóa một plate được quan
 sát cho mỗi beat. Vì vậy ba lần chạy có thể chọn cùng một hình. Đây là chủ ý
 để tách phần ngân sách nghiên cứu khỏi phần tác giả hình ảnh. Khi dự án có
 nhiều ứng viên đã được kiểm tra, Medium và High giữ lại nhiều phương án hơn
 để agent xem xét.

## Audio-capable review

Âm thanh có thể mang diễn xuất, phản ứng và ý nghĩa mà chỉ số không thấy. High,
XHigh và Max nên tạo `audio-review-packet` rồi đưa các đoạn WAV ngắn cho model
frontier có khả năng nghe. Model phải trả timestamp cho voice thừa, câu bị che,
nhạc lặp, click/pop, khoảng lặng sai và tiếng cảnh bị bỏ phí. Model không có
đầu vào audio chỉ được dùng như critic proxy. Không gửi toàn bộ media nếu các
đoạn đã chọn đủ để quyết định.

## Ngân sách độ rộng nguồn

Tìm nguồn có ngân sách riêng theo thời lượng. CineCore nhắm 500 URL ứng viên khác nhau cho mỗi phút thành phẩm trước khi agent chọn cảnh. Video vũ trụ 1 phút nhắm 500 ứng viên. Video 30 phút nhắm 15.000 ứng viên. Đây là metadata trước khi tải, xem trim và kiểm tra quyền. Dùng studio-discover --duration-minutes 30 --sweep --online --limit 20 và giữ REVIEW/BLOCK khi video.candidate_target_met còn false.
