# Audit GSAP, Anime.js và Remotion cho text/GFX

Đã đọc checkout ngoài tại `external/gsap` (`5e6c35f`), `external/animejs`
(`271ec67`) và `external/remotion` (`24a6068`) ngày 28/12/2026. Phạm vi tập trung vào text timing, seekability,
layout và khả năng làm adapter cho CineCore.

## GSAP

- `Timeline` giữ một playhead có thể `seek`, `time`, `progress` và `totalTime`. Render
  được gọi lại ngay khi seek để trạng thái DOM đúng với thời điểm đích.
- `SplitText` tách line, word và grapheme, giữ cấu trúc HTML lồng nhau, có
  `Intl.Segmenter` cho ký tự phức tạp và tự khôi phục markup gốc. Nó cũng có
  `aria-label`/`aria-hidden` để text animation không phá semantics.
- Stagger và label giúp text reveal bám nhịp mà không cần một timer riêng cho từng chữ.
- Điểm cần lấy vào CineCore là timeline seekable, split theo word/grapheme và motion
  recipe có thể tái dùng. GSAP không tự quyết định copy, cảnh hoặc sound.

## Anime.js

- `Timeline` và `Timer` có clock riêng, setter zero-duration, `seek` muted callback và
  composition takeover để nhiều tween cùng một property không đánh nhau.
- `TextSplitter` dùng `Intl.Segmenter` cho word/grapheme, hỗ trợ line/word/char,
  preserve HTML, `ResizeObserver` để split lại khi layout đổi và `revert()` để trả text
  về markup ban đầu.
- `create` API có stagger, spring/easing, loop và visual editor. Các tính năng này
  hữu ích cho prototype overlay nhưng không nên chạy trong Low/Medium nếu chỉ cần một
  title đứng yên.
- Điểm cần lấy vào CineCore là split có locale awareness, cleanup/revert và tránh
  tween chồng property. Anime.js không thay creative intent.

## Remotion

- `useCurrentFrame()` trả frame cục bộ của component. `Sequence` ánh xạ `from`,
  `durationInFrames`, `trimBefore`, `playbackRate`, crop và premount vào cùng frame
  clock. Đây là mô hình rõ nhất cho adapter frame-accurate.
- `interpolate()` tách input range, output range, easing và extrapolation. Các edge
  case như clamp, extend, posterize và range không đơn điệu đều có test riêng.
- `@remotion/captions` không chỉ vẽ chữ. `createTikTokStyleCaptions` gom token theo
  giới hạn thời lượng, ngắt ở silence, giữ token timing, page break và dùng
  `Intl.Segmenter` cho Han/Kana. `ensureMaxCharactersPerLine` xử lý giới hạn dòng.
- Remotion có renderer và batch infrastructure mạnh, nhưng kéo theo React, Node và
  license riêng. Nó phù hợp với High adapter khi cần composition nhiều lớp, preview và
  render hàng loạt.

## Quyết định cho CineCore

| Ý tưởng | Quyết định |
|---|---|
| Frame clock cục bộ kiểu Remotion `Sequence` | Dùng trong `motion_plan` High, không thay voice clock của CineCore |
| Seekable paused timeline kiểu GSAP | Dùng trong HyperFrames/Remotion adapter, bắt buộc deterministic và không dùng timer thật |
| Split word/grapheme có locale awareness | Đưa vào planner khi một editorial phrase thực sự cần kinetic text |
| Group token theo pause và giới hạn thời lượng | Dùng để tạo phrase groups, không bật caption tự động |
| Resize-driven reflow | Chỉ dùng trong preview/High. Render phải chốt font, size và safe area trước |
| React/Node renderer | Không thêm vào core. Chỉ route High khi ROI từ composition và batch render đủ lớn |
| Anime.js cùng GSAP | Không cài cả hai. Chọn runtime của adapter theo composition |

## Kết luận

Ba repo đều giải quyết tốt việc biến một plan đã có thành motion deterministic. Không repo
nào tự chọn đúng cảnh, viết nhịp lập luận, nghe production sound hay biết khi nào text là
thừa. CineCore giữ những phần đó ở creative seed, agent review và `creative-layers`.
Text mặc định vẫn vắng mặt. Khi xuất hiện, nó là graphics overlay có lý do, không phải
transcript bị đốt lên khung hình.

## Bằng chứng đã đọc

- `external/gsap/README.md`, `external/gsap/src/gsap-core.js`, `external/gsap/src/SplitText.js`
- `external/animejs/README.md`, `external/animejs/src/timeline/timeline.js`, `external/animejs/src/text/split.js`
- `external/remotion/README.md`, `external/remotion/packages/core/src/Sequence.tsx`,
  `external/remotion/packages/core/src/use-current-frame.ts`,
  `external/remotion/packages/core/src/interpolate.ts`
- `external/remotion/packages/captions/src/create-tiktok-style-captions.ts`,
  `external/remotion/packages/captions/src/ensure-max-characters-per-line.ts`
