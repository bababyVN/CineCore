# Chiến lược âm thanh của CineCore

CineCore giữ bốn đường âm thanh cho mỗi workprint.

- source_control giữ nguyên premix người dùng cung cấp sau khi project xác nhận nó được phép dùng.
- production_mix là nhánh mặc định cho video mới. Nó tạo voice, music, SFX và room tone từ input được phép.
- txt_independent dựng từ TXT hoặc SRT để kiểm tra tính di động hoặc thay lớp được phép.
- hybrid chỉ bật khi agent ghi rõ lớp nào được giữ, lớp nào được thay, headroom và lý do biên tập.

## Quy trình

1. Chạy audio-strategy --input SOURCE --out P/audio-strategy.json.
2. Với ý tưởng, TXT, kịch bản hoặc nhạc không có premix, chạy production_mix với voice, music, SFX và room tone.
3. Với video có tiếng, đánh dấu source_control chỉ sau khi project xác nhận premix được duyệt.
4. Render txt_independent để kiểm tra tính di động hoặc thay lớp được phép.
5. Nếu cần, chạy tách dialogue local để tạo sidechain. Giữ residual music/effects, duck nhẹ dưới lời và audition trước/sau.
6. So mức lời, khoảng im lặng, onset SFX, downbeat, mono fold-down và true peak. Không chọn bằng LUFS một mình.
7. Chỉ dùng hybrid sau khi người dựng đã nghe đoạn thay đổi.

## Tài nguyên

- Low kiểm tra strategy, waveform, production mix hoặc source control và proxy 450p.
- Medium kiểm tra stem/sidechain trên các đoạn rủi ro và proxy 720p.
- High chạy Bandit hoặc separator đã cache trên toàn đoạn, render 1080p và đo stereo/mono.
- XHigh/Max dành phần ngân sách còn lại cho các đoạn có speech masking, quote hoặc hard stop.

Bandit v2 speech ONNX là bộ tách dialogue tùy chọn. Model không tạo giọng và không tái tạo nhạc. Model file có license CC BY-SA 4.0, SHA-256 33a0c717281c33d582a6d958da12c7e50aa2a91281f0e8e525784b236bf509fb. CineCore phải ghi model, checksum, license và trạng thái cache vào audit.

## Vòng tự đánh giá

Agent xem và nghe production mix, source control nếu được duyệt, independent và hybrid. Nếu hybrid làm mất room tone, làm lộ artifact hoặc thay đổi ý đồ, quay về bản production trước đó. Nếu independent nghe giả, giữ nó như portability test và tìm voice/recording được duyệt. Không gọi một bản mix hoàn chỉnh bằng TTS thô là bản nâng cấp.
