# Dựng âm thanh theo nhịp biên tập

`production_mix` chỉ là bộ render. Chất lượng bắt đầu từ `sound_editorial`, trước khi trộn.

Planner nhận beat map có `start_s`, `end_s`, `text`, `mood`, `tags` và tùy chọn `event_s`, `sfx`. Nó tạo bốn stem độc lập.

- Dialogue giữ vai trò ưu tiên cao nhất.
- Music được chọn theo mood, vào sớm bằng pre-lap và có tail ngắn ở điểm cắt.
- Room tone chạy liên tục qua các cut để không tạo lỗ âm thanh.
- SFX chỉ được đặt lên hành động đã ghi trong beat. Không dùng SFX lấp chỗ trống.
- Reveal, punchline và nhịp thở tạo `silence_windows` để hạ music/SFX trong một khoảng ngắn có chủ ý.

Planner trả `required_assets` nếu thiếu score, room tone hoặc SFX. Trạng thái `REVIEW` phải được xử lý trước khi render. Khi plan đã sẵn sàng, truyền JSON đó vào `production-mix`, rồi chạy `audio-audit` sau mọi thay đổi picture hoặc timing.

Nguồn tham khảo research

- [Filmmaker Genius — Film Sound Layers](https://filmmakergenius.com/academy/sound-design-for-film/film-sound-layers)
- [FilmDaft — Sound Design in Film](https://filmdaft.com/what-is-sound-design-in-film-definition/)
- [Adobe — Automatically duck audio in Premiere](https://helpx.adobe.com/premiere/desktop/add-audio-effects/adjust-volume-and-levels/automatically-duck-audio.html)
- [EBU R 128](https://tech.ebu.ch/docs/r/r128.pdf)
