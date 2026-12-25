# Mục tiêu chất lượng CineCore

Mục tiêu không phải làm một video có cùng đề tài với video mẫu. Mục tiêu là đạt cùng chuẩn trải nghiệm ở mọi đầu vào có thể.

## Bốn tầng bắt buộc

1. **Ý đồ và lập luận**. Agent phải tự chọn hook, nhận ra nhịp lập luận, cú mỉa mai, câu hỏi, phản ứng và payoff. Mỗi cut có một lý do diễn xuất hoặc lập luận.
2. **Hình ảnh**. Shot phải chứng minh hoặc diễn đạt đúng beat. Giữ hướng nhìn, hướng chuyển động, quy mô, ánh sáng và không gian. Cảnh đẹp nhưng sai nghĩa bị loại.
3. **Âm thanh**. Video mới dùng production_mix gồm voice, music, SFX và room tone. Có source premix được duyệt thì giữ source_control để làm chuẩn. Không dùng TTS thô làm final mix. Có speech clock, ducking, hard stop, khoảng im lặng, mono fold-down và true peak check.
4. **Đánh giá**. Agent xem và nghe contact sheet, full workprint, mono fold-down và các mốc rủi ro. Nó phải ghi điểm yếu, sửa một thay đổi có ROI cao, dựng lại và so trước/sau.

## Gate trước khi gọi là tốt

- Hook có câu hỏi hoặc lực kéo trong 1 giây đầu.
- Mỗi đoạn đổi ý có thay đổi hình hoặc giữ có chủ đích.
- Không có shot trang trí kéo dài khi narration đã đổi proposition.
- Voice nghe liên tục, không bị đổi character giữa câu.
- Music và SFX có onset gắn với hành động hoặc chuyển ý.
- Khoảng im lặng được dùng như quyết định dựng.
- Không có clipping, mono cancellation, subtitle overflow, frozen EOF frame hoặc source trim ngoài evidence boundary.
- Low, Medium và High dùng cùng timeline. Chúng chỉ thay đổi độ phân giải và ngân sách kiểm tra.
- Final vẫn ghi rõ rights, model, source, checksum và những gì agent chưa thể tự xác nhận.

## Vòng lặp phát triển

`audit hiện trạng -> benchmark -> dựng baseline -> nghe/xem -> tìm lỗi -> sửa một nguyên nhân -> dựng lại -> đo lại -> giữ thay đổi nếu điểm tăng`

Vòng lặp này chạy trong lúc nâng cấp hệ thống. Mỗi video mới chỉ dùng mức tài nguyên đã chọn, không mặc định đốt toàn bộ ngân sách nghiên cứu.
