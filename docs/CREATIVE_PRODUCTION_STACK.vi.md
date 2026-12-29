# Creative production stack

Đây là hợp đồng ở tầng nhà máy. Agent có thể chạy qua Claude, ChatGPT, Antigravity hoặc một client tương thích MCP. CineCore giữ vai trò kiểm tra bằng chứng, timeline và render. Agent vẫn là đạo diễn.

```text
input bất kỳ
  ├─ idea / script / SRT / voice / song / film folder
  ↓
factory-intake + provenance
  ↓
creative seed
  ├─ promise, question, first image, turn, payoff, final button
  ↓
research + source audition
  ↓
beat map và voice word clock
  ├─ picture decisions
  ├─ voice performance
  ├─ production sound
  └─ text / graphics events
  ↓
parallel passes
  ├─ picture edit
  ├─ voice edit
  ├─ sound edit
  │   ├─ scene dialogue
  │   ├─ diegetic texture
  │   ├─ room tone
  │   ├─ sparse licensed SFX
  │   └─ music only when it earns the beat
  └─ optional text / GFX edit (overlay-first)
      ├─ word events
      ├─ safe area
      ├─ contrast
      └─ motion reason
  ↓
production mix + GFX render + studio reel
  ↓
self-review
  ├─ audio-capable listener when available
  ├─ watch critic
  ├─ reference compare
  └─ quality loop
  ↓
patch the weakest beat
  ↓
render again until the selected gate improves
```

## Quy tắc sáng tạo

- Voice là performance. Breath, pause, emphasis và room perspective được giữ như nội dung.
- Sound đổi theo nguyên nhân trong hình. Room tone là cầu nối mặc định. Crossfade ngắn được dùng trước khi cân nhắc hard stop.
- Không dùng score liên tục hoặc procedural SFX để lấp khoảng trống. Mỗi cue phải có provenance, license hoặc source offset.
- Text không phải subtitle mặc định. Chỉ thêm title, callout, lower-third hoặc phrase khi nó làm rõ ý, nhịp hoặc bằng chứng và ghi `editorial_reason`. Caption layer chỉ được bật bằng `captions_allowed=true`. Kinetic typography không được che footage yếu.
- Text mặc định chạy như overlay trên footage. `full_frame` chỉ được dùng khi beat có `full_frame_reason` rõ ràng, ví dụ mở đầu, thẻ chương hoặc payoff. Title card không được trở thành cách thay footage.
- Một video có thể không có music. Một video có thể chỉ có voice, room tone, source texture và vài cue event-locked.
- Picture và sound là hai vòng riêng. Khi picture đã được người dựng hoặc agent đa phương thức duyệt, các vòng sửa sound phải giữ nguyên picture plan và chạy `reference-compare --picture-lock`. Chốt này đo nhịp, close-up, độ dài climax và chặn regression số học. Người dựng vẫn phải đánh giá ý nghĩa, sự mỉa mai, nguyên nhân/phản ứng và cảm xúc của từng beat bằng nội dung nhìn-nghe được, không dùng khớp frame làm mục tiêu thay thế.

## Phân bổ tài nguyên

| Mode | Mục tiêu | Quota | Đầu ra |
|---|---|---|---|
| Low | kiểm tra ý tưởng và nhịp | một repair pass, ít candidate | preview, QC, danh sách lỗi |
| Medium | bản dựng dùng được | ba repair pass, nhiều candidate cho beat quan trọng | workprint 1080p, audio packet, critic |
| High | bản dựng cạnh tranh | sáu repair pass, research rộng, listener review | workprint 1080p, source receipts, GFX và mix audit |

Các mode không hạ evidence floor. Chúng chỉ thay đổi độ rộng research, số candidate và quota review.

## Gate tối thiểu

- Picture có observed trim hoặc graphic có citation.
- Voice có word clock và không bị bed che.
- Sound có layer được chọn vì beat, room tone nối các chuyển cảnh và không có cue chưa có provenance.
- Nếu có text, layer có word event, safe area và contrast. Không có text vẫn là một plan hợp lệ.
- Render đạt duration, peak, finite samples, mono safety và creative gate.
- Listener hoặc agent đa phương thức phải nghe audio packet trước khi chấm cảm xúc. Numeric QC không thay được bước này.
- Nếu picture-lock trả `BLOCK`, không được promote bản mix dù sound critic đã pass. Khôi phục picture baseline rồi mới tiếp tục vòng sound.
