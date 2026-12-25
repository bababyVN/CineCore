# Production mix

Đây là đường âm thanh mặc định cho video mới khi không có premix đã duyệt.

Plan JSON schema 1 gồm `duration_s` và các layer có `path`, `role`, `start_s`, `gain_db`, `loop`. Role hợp lệ là `voice`, `music`, `sfx` và `room_tone`. Phải có ít nhất một layer voice.

```json
{
  "schema": 1,
  "duration_s": 60,
  "layers": [
    {"path": "audio/voice.wav", "role": "voice", "gain_db": -3},
    {"path": "audio/score.wav", "role": "music", "gain_db": -16, "loop": true},
    {"path": "audio/room.wav", "role": "room_tone", "gain_db": -28, "loop": true}
  ]
}
```

Worker `production-mix` chuẩn hóa về stereo 48 kHz, trộn các bus, duck bed dưới voice, giới hạn đỉnh và ghi master WAV cùng báo cáo JSON. `audio-audit` có thể chạy độc lập sau mỗi lần đổi timeline. Báo cáo đạt khi thời lượng khớp, không vượt đỉnh, không có mẫu vô hạn, không triệt tiêu khi gập mono và không im lặng toàn bộ.

Đường này tạo soundtrack mới từ các lớp được duyệt. Nó không tuyên bố tái tạo nhạc hay giọng của video tham chiếu.
