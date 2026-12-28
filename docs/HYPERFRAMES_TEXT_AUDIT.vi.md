# Audit text/GFX của HyperFrames

Đã đọc checkout ngoài `external/hyperframes` tại commit `24d6e14`, được clone ngày 28/12/2026.
HyperFrames không coi text là một track phụ đề bắt buộc. Skill chính ghi rõ video mới
không thêm voice-over hoặc captions nếu brief không yêu cầu. Khi có text, họ tách
`data-track-kind="graphics"` khỏi track `captions`.

## Cách họ dựng text

1. **Text là HTML component có thời gian.** Mỗi layer có `class="clip"`, `data-start`,
   `data-duration` và ID ổn định. Composition dùng một paused timeline, nên preview,
   scrub và render đều đi qua cùng một frame clock.
2. **Text được dựng để chỉnh sửa lại.** Copy, màu và media là variables. Registry có
   block/component tái sử dụng như lower-third, title, caption style và text treatment.
   Agent tìm registry trước khi tự viết một hiệu ứng đã có.
3. **An toàn và vừa khung là gate.** Key text nằm trong title-safe 80%, nội dung khác
   trong action-safe 90%. `fitTextFontSize` co chữ theo ink width thay vì đoán bằng mắt.
   Contrast, shadow/scrim và độ sáng footage quyết định cách blend.
4. **Timing theo ngữ nghĩa.** Caption group chỉ có một nhóm đang hiện, được chia theo
   nhịp câu và pause. Title giữ đứng yên sau khi hạ xuống. Entrance thay đổi theo vai
   trò, còn exit có hard kill để không sót layer khi seek ngược.
5. **Motion cần lý do.** HyperFrames khuyến cáo không dùng fade/slide giống nhau cho mọi
   scene và không thêm motion để che footage yếu. Motion assertion có thể kiểm tra phần tử
   xuất hiện đúng hạn, thứ tự và không tràn khung.
6. **Deterministic.** Không dùng clock thật, timer, network fetch hoặc random không seed.
   Một timeline là hàm thuần của thời gian frame. Đây là phần phù hợp nhất để mượn vào
   High adapter của CineCore.

## Điều CineCore lấy vào

- `creative-layers` giữ text **optional**, overlay-first và bắt buộc `editorial_reason`.
- Không tạo caption track tự động. `track_kind` mặc định là `graphics`; caption chỉ
  hợp lệ khi plan bật `captions_allowed=true`. Text chỉ được thêm khi beat cần title, callout,
  lower-third hoặc một phrase có giá trị biên tập.
- GFX plan nên giữ `layer_id`, `start_s`, `end_s`, `render_mode`, `safe_area`,
  `contrast_ratio`, `motion_reason` và word events nếu text bám voice clock.
- Adapter HyperFrames/Remotion chỉ nhận plan đã qua `creative-layers`. Nó không được
  tự chọn cảnh, tự thêm subtitle, thay sound design hoặc bỏ qua evidence gate.

## Những gì không nhập vào core

- Không thêm HyperFrames, GSAP hoặc Node runtime vào đường Low/Medium.
- Không dùng karaoke hoặc từng-word caption như mặc định cho video điện ảnh.
- Không gọi một demo caption là production result. Caption chỉ xuất hiện khi creative
  seed ghi rõ nó đang làm rõ ý, nhịp hoặc bằng chứng.

## Bằng chứng đọc repo

- `external/hyperframes/skills/hyperframes/SKILL.md`
- `external/hyperframes/skills/hyperframes/references/captions.md`
- `external/hyperframes/skills/hyperframes/references/overlays.md`
- `external/hyperframes/skills/hyperframes/references/motion.md`
- `external/hyperframes/skills/hyperframes-registry/references/templates.md`
- `external/hyperframes/registry/components/caption-editorial-emphasis/caption-editorial-emphasis.html`
- `external/hyperframes/registry/blocks/lt-clean-bar/lt-clean-bar.html`
