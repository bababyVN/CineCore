# Dựng âm thanh theo nhịp biên tập

`production_mix` chỉ là bộ render. Chất lượng bắt đầu từ `sound_editorial`, trước khi trộn.

Khi reel dùng video có audio, chạy `sound-reel-bridge` trước. Công cụ này ghi lại `source_audio_candidate` và `source_in_s` cho từng shot theo đúng trim. Đây là candidate cho tiếng hiện trường, thoại trong cảnh, động cơ, gió, phòng hoặc khoảng trống. Candidate không tự đi vào master trong `review`, vì video nguồn thường đã chứa lời bình. `--audition` tạo một reel nghe ngắn ghép các candidate với khoảng nghỉ giữa chúng. `--policy auto-safe` đo RMS, peak và transient ngắn để giữ texture có bằng chứng, nhưng vẫn để câu có speech overlap ở trạng thái cần nghe. `--policy auto-source-control` giữ các đoạn nguồn đã được project duyệt. Không policy nào thay thế việc nghe.

Model có khả năng nghe và xem được dùng cho quyết định nghệ thuật. Chạy `audio-review-packet` để tạo các WAV ngắn, manifest và prompt JSON. Model phải nghe trước khi chấm, ghi timestamp cho giọng thừa, câu bị che, nhạc lặp, click/pop, khoảng lặng sai hoặc tiếng cảnh bị bỏ phí. Điểm LUFS chỉ là gate kỹ thuật.

Planner nhận beat map có `start_s`, `end_s`, `text`, `mood`, `tags` và tùy chọn `event_s`, `sfx`. Nó tạo sáu stem độc lập. `assets.voice` là tùy chọn cho video song-led hoặc ambience-led. Khi không có voice, planner tạo voice bus rỗng và vẫn yêu cầu ít nhất một lớp music, ambience, diegetic hoặc SFX đã duyệt.

- Dialogue giữ vai trò ưu tiên cao nhất. Thoại trong cảnh được ghi thành `scene_dialogue`, có thể trả lời, chất vấn hoặc châm biếm lời dẫn. Khi bus này xuất hiện, voice-over được duck ngắn theo đúng cửa sổ thoại để câu trong hình được nghe như một diễn viên đang tham gia lập luận.
- Music được chọn theo mood, vào sớm bằng pre-lap và có tail ngắn ở điểm cắt.
- Room tone chạy liên tục qua các cut để không tạo lỗ âm thanh. J-cut và L-cut chỉ được dùng khi cue có source clock được duyệt.
- SFX chỉ được đặt lên hành động đã ghi trong beat. Không dùng SFX lấp chỗ trống.
- Reveal, punchline và nhịp thở tạo `silence_windows` để hạ music/SFX trong một khoảng ngắn có chủ ý.

Planner trả `required_assets` nếu thiếu score, room tone hoặc SFX. Trạng thái `REVIEW` phải được xử lý trước khi render. Khi plan đã sẵn sàng, truyền JSON đó vào `production-mix`, rồi chạy `audio-audit` sau mọi thay đổi picture hoặc timing.

Sau khi mix, truyền thêm báo cáo JSON của `production-mix` vào `sound-critic --mix-report`. Critic sẽ đọc `scene_windows` do renderer đo từ từng bus, kiểm tra thoại trong cảnh có nằm trước voice-over hay không, và dùng `bed_output` để đo các khoảng music/SFX đã được hạ. Không có scene dialogue thì kiểm tra này không tự tạo điểm phạt, còn cue đã khai báo mà không có bằng chứng foreground sẽ làm pass thất bại.

Khi cần một vòng tự sửa có giới hạn, dùng `quality-loop --plan PLAN --out MASTER.wav`. Worker dựng lại, chạy critic, đo headroom thoại trên từng speech window, tăng tối đa 2 dB cho thoại trong cảnh hoặc 2 dB ducking nhạc khi đúng lỗi tương ứng, rồi giữ bản PASS tốt nhất. Bản PASS luôn được ưu tiên hơn bản có điểm proxy cao nhưng còn lỗi cứng. Nó không tự điền asset thiếu, không tự giữ lời bình nguồn và ghi `MASTER.quality-loop.json` để agent biết từng vòng đã thay đổi gì.

`required_assets` và trạng thái `REVIEW/BLOCK` là hard gate của quality loop. Một mix đạt loudness vẫn ở `REVIEW` nếu thiếu room tone, SFX, source audio đã duyệt hoặc asset được planner yêu cầu.

Nếu không có score được duyệt, `cinematic-score` tạo score phrase-based từ sample local hoặc fallback portable. Score phải có phrase clock, downbeat thưa, điểm dừng trước reveal và manifest nguồn.

Sample local được gain-stage có giới hạn trước khi xếp phrase. Điều này tránh lỗi sample orchestral có peak rất thấp khiến score biến mất dưới narration. Editorial gain vẫn áp dụng theo mood và ducking, còn ceiling cuối cùng bảo vệ true peak của master.

Nguồn tham khảo research

- [Filmmaker Genius — Film Sound Layers](https://filmmakergenius.com/academy/sound-design-for-film/film-sound-layers)
- [FilmDaft — Sound Design in Film](https://filmdaft.com/what-is-sound-design-in-film-definition/)
- [Adobe — Automatically duck audio in Premiere](https://helpx.adobe.com/premiere/desktop/add-audio-effects/adjust-volume-and-levels/automatically-duck-audio.html)
- [EBU R 128](https://tech.ebu.ch/docs/r/r128.pdf)
