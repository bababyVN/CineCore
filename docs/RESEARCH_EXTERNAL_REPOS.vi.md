# Nghiên cứu thành phần ngoài · 28/12/2026

Mục tiêu là tăng chất lượng cảm nhận được với bằng chứng trước/sau. Không thêm
dependency chỉ vì repo nổi tiếng. Các số liệu lấy từ GitHub API và README tại
ngày nghiên cứu. Repo ngoài chỉ là thành phần tùy chọn.

| Repo | Vai trò | Bằng chứng và rủi ro | Quyết định |
|---|---|---|---|
| [WhisperX](https://github.com/m-bain/whisperX) | word timestamp, alignment, diarization | BSD-2-Clause, 27k stars, cập nhật 24/12/2026. Cần model/GPU và pyannote. | Adapter tùy chọn cho word clock. Không thay aligner hiện tại khi model chưa có. |
| [python-audio-separator](https://github.com/nomadkaraoke/python-audio-separator) | tách vocal/instrumental và stem | MIT, 1.6k stars, cập nhật 24/12/2026. Có MDX, VR, Demucs, MDXC. Cần VRAM, model license và provenance. | Dùng sau `audio-review-packet` ở High. Không tự duyệt stem. |
| [PySceneDetect](https://github.com/Breakthrough/PySceneDetect) | scene cut detection, save frame | BSD-3-Clause, 5.9k stars, cập nhật 28/12/2026. Không hiểu ý nghĩa hay cảm xúc. | Adapter Low/Medium cho shot boundary. Critic nội bộ giữ gate nội dung. |
| [Remotion](https://github.com/remotion-dev/remotion) | kinetic text, subtitle, motion compositor | Monorepo hiện có `Sequence`, `useCurrentFrame`, `interpolate` và `@remotion/captions`. Mạnh ở design system và batch render, thêm Node và license đặc biệt cần review. | Adapter High/XHigh cho title/mask và batch render. Không thay core FFmpeg. Caption chỉ bật theo intent. |
| [OpenTimelineIO](https://github.com/AcademySoftwareFoundation/OpenTimelineIO) | trao đổi timeline với NLE | Apache-2.0, 2.2k stars. API ổn định, không render hay chấm chất lượng. | Chỉ dùng ở export interchange sau PASS. |
| [HyperFrames](https://github.com/heygen-com/hyperframes) | HTML/CSS/JS, seekable animation, agent skills và render MP4 | Apache-2.0, 115k stars trong GitHub API ngày 28/12/2026. Có CLI, preview, lint, audio mix và skill cho Codex/Claude. Cần Node 22.19+ và FFmpeg. Không tự chọn cảnh hay nghe cảm xúc. | Adapter High cho motion graphics, title, mask và editable composition. Không thay CineCore evidence/edit gate. Không cài vào core lúc này. |
| [GSAP](https://github.com/greensock/GSAP) | timeline/easing/motion-path cho HTML/SVG/canvas/WebGL | README hiện tại ghi core zero-dependency và bộ plugin miễn phí cho commercial use theo standard license. `Timeline.seek()` render lại trạng thái đích. Không dựng story hay sound. | Dùng như dependency tùy chọn bên trong HyperFrames/Remotion adapter khi cần typography hoặc camera move phức tạp. Không thêm trực tiếp vào CineCore. |
| [Anime.js](https://github.com/juliangarnier/anime) | animation CSS/SVG/Canvas/WebGL/WebGPU | MIT, 76k stars trong GitHub API. Nhẹ và có visual editor, nhưng trùng vai trò GSAP và thêm một runtime. | Không thêm. Chọn một motion runtime theo project, ưu tiên HyperFrames native hoặc GSAP khi có timing phức tạp. |
| [EVA Video Style](https://github.com/RoverEva/eva-video-style) | tham khảo template → preview → QA | MIT, 173 stars. Talking-head oriented, dễ làm video đồng dạng. | Chỉ học contract, không nhập template. |
| [OmniEdit Pro](https://github.com/NishidhJasani1605/OmniEdit-Pro-Video-Editing-Skill) | tham khảo skill caption, cutout, layout | MIT, repo nhỏ, thiên về short-form talking head và cài từ Git. | Không cài. Trích nguyên tắc word-sync và QA vào skill nội bộ. |
| [Agent Reach](https://github.com/Panniantong/agent-reach) | registry kênh, search, subtitle/transcript, cache/resume, mã lỗi JSON | MIT, chạy cục bộ, YouTube dùng yt-dlp. Có thể bị rate-limit hoặc cần setup. Transcript không chứng minh khung hình hay quyền. | Dùng adapter tùy chọn `workers/agent_reach_adapter.py` cho source reach. Không dùng cloud/paid route và không để nó quyết định cảnh. |

## Thứ tự ROI

1. Word clock và scene boundaries local. Đo sai số timestamp, boundary đúng và thời gian decode.
2. Audio separation có review. Đo speech headroom, leakage trong cửa sổ scene dialogue và timestamped fixes.
3. Remotion chỉ ở mode cao khi có lý do motion. Đo collision, readability, render time và review.
4. OTIO ở cổng handoff. Đo round-trip frame/timecode và provenance.
5. HyperFrames/GSAP ở High khi shot đã được chọn và cần một lớp motion có thể sửa được. Đo frame determinism, text readability, collision, render time và audio sync. Không dùng motion runtime để che thiếu footage hay ý tưởng.

Không repo nào tự tạo nhịp lập luận, cú mỉa mai hay chọn đúng cảnh. Những phần đó
nằm ở creative seed, agent review và vòng xem/nghe. Repo ngoài chỉ được nâng một
nút đo được trong dây chuyền.
