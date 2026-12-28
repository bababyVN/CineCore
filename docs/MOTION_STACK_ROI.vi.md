# Motion stack có ROI

Motion graphics là lớp trình bày. Nó không thay thế lựa chọn cảnh, diễn xuất, production sound hay lượt nghe.

| Thành phần | Dùng cho | Quyết định hiện tại |
|---|---|---|
| Rust + FFmpeg hiện có | render cắt, audio, HTML/SVG, export | giữ làm lõi portable |
| Remotion | composition React có frame clock, text, mask, subtitle, preview | thêm ở lớp tùy chọn khi cần template motion phức tạp |
| GSAP | timeline easing cho text, camera 2D, callout | dùng bên trong adapter Remotion nếu cần điều khiển nhiều keyframe |
| Anime.js | motion UI nhẹ, ít dependency | chỉ dùng cho prototype hoặc overlay đơn giản |
| HyperFrames | HTML/CSS/JS seekable animation, local CLI, preview, lint, agent skills và audio-aware producer | Apache-2.0. Chỉ làm adapter High cho motion graphics/editable composition. Không thay CineCore evidence, sound hoặc creative gates. Chưa thêm dependency |

Implementation audit của GSAP, Anime.js và Remotion được ghi ở
`docs/MOTION_REPOS_TEXT_AUDIT.vi.md`. Các pattern có ROI là local frame mapping,
seekable paused timeline, locale-aware word/grapheme split và grouping theo silence.

## Ranh giới kiến trúc

- Agent tạo `motion_plan.json` với beat, frame, easing, anchor, safe area và lý do biên tập.
- Adapter Remotion hoặc renderer hiện có biến plan thành MP4. Cùng một plan phải render lại được trên máy khác.
- Audio vẫn bám `source clock`, `J/L cut`, `room tone`, silence window và `production_mix`.
- Không chấm motion bằng số keyframe. Critic kiểm tra đúng thời điểm, không che mặt/chữ, không rung vô cớ và không làm yếu nhịp âm thanh.
- HyperFrames/GSAP chỉ được gọi sau khi `reference-compare` đã PASS hoặc agent ghi rõ vì sao motion là beat nội dung. Animation không được che candidate footage yếu.

## Khi đáng thêm Remotion

Thêm khi project có nhiều lower-third, kinetic typography, masks hoặc layout cần preview nhanh trong trình duyệt. Không thêm chỉ để tạo zoom, shake hay transition cho cảnh thiếu nội dung. Native HTML/SVG đang đủ cho các overlay hiện có và giữ chi phí cài đặt thấp.
