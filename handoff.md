# CineCore · bàn giao 30/12/2026

## Mục tiêu
Nhà máy video đa đầu vào cho Claude, Antigravity và ChatGPT. Vòng chuẩn là nghiên cứu → dựng → tự xem/nghe → sửa → kiểm chứng. CineCore là thành phần ngoài, agent giữ ý đồ và bằng chứng.

## Kiểm tra phim dài · 29/12
- Đối chứng tại `79e39ff`. Mẫu dài 19:16,96. Bản thử đứng hình và mất tiếng 08:05–08:55 vẫn được `reference-compare` cho PASS 96,38. Báo cáo ở `work/longform-1229/before.json`.
- Medium, 96 yêu cầu giả lập, 4 phút phủ 4/4, 20 phút phủ 6/20 (9/300 nhịp). Thử riêng API công khai với 2 cụm từ được duyệt có 3 phản hồi thành công, một lần Commons báo bận. Không suy diễn nguyên nhân trên máy khác khi chưa có log.

- Sau sửa lịch, 24 yêu cầu mô phỏng chạm 20/20 phút ở cả ba mức. Medium 96 yêu cầu chạm 96/300 nhịp. Chuyển trang và resume cùng revision bao phủ 300/300 nhịp sau 13/4/2 trang Low/Medium/High. Đây là phản hồi mô phỏng, chưa phải cảnh được chọn. Kiểm thử gói độc lập 30 phút và 9 bài metadata đạt. Dữ liệu ở `work/longform-1229/{plain-coverage-after,all-pages}.json`.

- Đo 20 khoảng trên mẫu 1080p và proxy. So mẫu với proxy sạch PASS 98,53. Bản hỏng chuyển thành REVIEW duy nhất phút 9, mất tiếng 485018–535011 ms, hình giữ 51042 ms. Dựng lại vùng 482–537 s từ nguồn sạch trả PASS 99,67. Xem `work/longform-1229/{control,after,repaired}.json`. Đây là kiểm thử kỹ thuật, chưa phải một tác phẩm độc lập.

- Hoán đổi hình phút 9 và 17, giữ tiếng. Bản đo thuần nhịp PASS 99,27. Thêm đối chiếu dHash cho hai bản có chung đa số khung mẫu, trả REVIEW [9, 17] cùng điểm. Không áp thứ tự cảnh giữa hai tác phẩm khác nhau. Gọi 4 API công khai, 3 thành công, 16 URL, 0 cảnh được duyệt tự động. Mô phỏng mất một kho vẫn phủ 20/20 phút trong 24 yêu cầu. 10 bài metadata, 10 bài đo phim và 38 bài Rust đạt.

- Hợp đồng giả lập 300 nhịp x 4 giây từ một phim với các cảnh khác nhau. Bản cũ để trống 75 nhịp. Bản sửa chọn 300/300 và đợi duyệt đủ 20 phút. Thay trim 9,17 → REVIEW 9,17. Xóa chứng cứ cuối → BLOCK 20. Ghi đè minute-plan.json không qua được. Mốc giả lập ở `work/longform-1229/review-checks.json`. Gói nghe trên proxy lỗi Low/Medium/High có 20/39/58 WAV, đủ 20 khoảng, phát hiện khoảng câm ở phút 9.

- Long-form worker có preflight runtime trong `doctor`, dùng đúng Python `.studio-venv` khi có, và embedded reference worker giống nhau ở CLI/MCP. Tìm web mặc định 24 request mỗi sweep có resume, không tự mở rộng thành hàng nghìn request. Hai bản skill byte-identical và hướng dẫn đã có `minute-plan.json` cùng `minute_reviews`.
- Commit ổn định hiện tại đã push lên `main` và `upgrade/edit-room`: `7837dd2` (`Shorten beginner install prompt`). Các commit nền tảng trước đó gồm `bccbe37` và `e00dfb0`. Báo cáo dễ đọc ở `outputs/CineCore-20p-1229/README.vi.md`.

## Cài đầy đủ cho máy mới · 29/12
- Máy mới trước đây chỉ cài lõi vì `BEGINNER_INSTALL_PROMPT` nói thư viện nặng chỉ bổ sung khi cần. Đã hợp nhất luồng beginner với full install. Prompt mới cài toàn bộ extras `vision-gpu,crawler,audio-pro,review,scale,stems,test`, warm model local bằng `tools/warm_models.py`, tạo F5-TTS venv riêng, rồi build MCP và skill.
- `tools/warm_models.py --dry-run` kiểm tra đủ 5 mục SigLIP2, faster-whisper small, GroundingDINO, SAM2.1 và Depth Anything V2, ghi trạng thái từng model và không upload media. `tests/test_beginner_install_contract.py` và `tests/test_warm_models.py` đạt. Toàn bộ Python test hiện **115 passed**.
- `BEGINNER_INSTALL_PROMPT.vi.md`, bản tiếng Anh, `START_HERE`, README và `INSTALL_ALL_PROMPT` đã đồng bộ. Gói optional research vẫn ghi license, không tự giả vờ thương mại-ready.
- Prompt người dùng đã rút thành 4 dòng ý chính. Nó chỉ trỏ tới prompt chi tiết trong GitHub rồi yêu cầu agent tự chạy full install, giữ dữ liệu, không trả phí/upload và báo trạng thái. Bản Việt/Anh trong `BEGINNER_INSTALL_PROMPT` và `START_HERE` cùng dùng cấu trúc ngắn này.

## Cài lần đầu và dùng kịch bản · 29/12
- Một tin nhắn dùng cho cài mới và thay bản cũ, lấy hướng dẫn trực tiếp từ `main`. Thử với hai bản cùng số 0.10.0 (tag `v0.10.0` và mã tại `e63db04`) trên ba hồ sơ tách biệt. Đã xác nhận xung đột khi ghi đè, cài thử riêng, khôi phục, chuyển gói, đọc TXT, gỡ gói thử cũ và giữ nguyên dữ liệu mẫu. Không đụng bản cài thật. Log `work/handoff/logs/old-install-upgrade-1229.log`.
- GitHub `v0.10.0` giữ ở `a11c4e7`. Bản tải sạch `9676fcc` trên Windows, Python 3.12 trong venv, `pip install -e .`, GNU build và `doctor` chạy được. `studio-plan` và `studio-check` trên ví dụ đều PASS. Log ở `work/handoff/logs/nontech-*-1229.log`.
- Chỉ có TXT tiếng Việt, không media, `studio-guide` trả `prepare_script`, `factory-intake` trả `READY_FOR_PLAN`. Agent phải đọc lời, đề xuất cách kể trước khi có mốc lời thật. Không chạy `studio-start` trên TXT chưa có mốc.
- Hai tin nhắn và hội thoại mẫu ở `docs/START_HERE.vi.md` cùng bản tiếng Anh, liên kết ở đầu README. Đã thử cài tách biệt cho Claude, Codex và Antigravity. CLI và MCP tiếp nhận TXT không cần phim hay giọng, chỉ dẫn agent hỏi từng câu. Chưa thử trực tiếp giao diện của ba ứng dụng.
- Đã sửa lỗi tiền tố đường dẫn Windows khi MCP giới hạn thư mục. Kiểm thử thật nhận TXT hợp lệ, chặn đường dẫn ngoài dự án và không ghi đè. 107 bài Python, hai kiểm thử Studio, 108 lệnh CLI, bản dựng GNU và MCP đều đạt. Log `work/handoff/logs/onboarding-tests-1229.log` và `nontech-mcp-fixed-1229.log`.
- Đã đối chiếu hướng dẫn tiếng Việt và tiếng Anh công khai tại `4ac452a`. Đã thử lại cài sạch trên Windows trong `Máy mới` với bản sửa MinGW, Python cp1252 và hồ sơ `Khách mới`. Ví dụ PASS, dự án `Video đầu tiên` nhận TXT. Lỗi sao chép giả lập vẫn giữ tệp chạy cũ. MinGW cần đường dẫn tạm ASCII. Bản chuyển tiếp ở `outputs/CineCore-hai-tin-nhan-cho-nguoi-moi.txt`.

## Đã kiểm chứng
- `python -m pytest -q` đạt **115 passed** ở vòng kiểm chứng cuối. `cargo +stable-x86_64-pc-windows-gnu test --locked -p cinecore-studio` đạt 38 bài, CLI contract và skill contract đều đạt.
- Hook control `outputs/CineCore-hook-remake-v20/remake-source-performance-60s.mp4` là 60 giây đầu file người dùng, 1920x1080, 23.98 fps, stereo 48 kHz, −16.4 LUFS, 3.8 LU LRA.
- Independent cut tốt nhất hiện tại `outputs/CineCore-hook-remake-v24/review.mp4`, 49 picture decisions, audio source-control gốc, 60 giây, 1920x1080, 24 fps, stereo 48 kHz. So sánh ở `outputs/CineCore-hook-remake-v24/compare-v20-v24.mp4`.
- Benchmark bám mẫu `outputs/CineCore-hook-remake-v27-reference-faithful/review.mp4` và demo tiện mở `outputs/CineCore-hook-demo-60s.mp4`. Đây là benchmark, không gọi là independent remake.
- `reference_style_compare.py` hiện so picture DNA và audio DNA gồm loudness, true peak, LRA, duration và soundtrack presence. V24 trả `REVIEW 72.10`. V27 trả `PASS 100.0` ở `outputs/CineCore-hook-remake-v27-reference-faithful/reference-compare-audio-final.json`.
- Picture DNA có thêm `visual_repetition_ratio` để bắt candidate lặp motif quá dày. Đây là proxy hỗ trợ critic, không thay người xem.
- V26 close-up pass trả 69.01, V28 motif pass 70.26, V29 motif-diverse pass 62.85. Đều giữ làm research artifact, không promote. V30 broadcast-mastered source audio giảm LRA 3.8→2.3 LU và bị gate cảnh báo.
- Audio packet High có 16 WAV ở `outputs/CineCore-hook-remake-v24/audio-review-packet-v1/`.

## Hệ thống đã nâng
- Worker, Rust CLI, MCP và hai bản skill có `reference-compare`. MCP tự fallback trực tiếp sang Python worker khi binary cũ chưa có subcommand. Đã gọi thử JSON-RPC thật với binary cũ và nhận đúng `REVIEW 72.10`.
- Skill yêu cầu chạy gate sau render, dùng recommendation đầu tiên rồi mới promote. Hai bản skill byte-identical.
- Nghiên cứu ngoài ở `docs/RESEARCH_EXTERNAL_REPOS.vi.md`. WhisperX, audio-separator, PySceneDetect, Remotion, HyperFrames, GSAP, Anime.js và OTIO chỉ là adapter tùy chọn. HyperFrames/GSAP chỉ dành cho High motion graphics, không thay evidence hoặc creative edit gate.
- Sơ đồ trạng thái CineCore cũ ở `docs/CINECORE_STATE_OLD.vi.md`. Khoảng trống chính là giữa Critic và Patch, nơi trước đây chưa có reference drift gate.
- `factory-intake` creative seed giờ có explicit blanks cho `first_specific_image`, `expectation_turn`, `emotional_payoff` và `final_button`, để agent phải khóa ý đồ trước khi hunt source.

## Quyết định
Giữ voice clock làm master. Có source audio thì đo và audition trước khi giữ source-control. Không có source thì dựng production mix sáu bus `voice`, `scene_dialogue`, `diegetic`, `music`, `sfx`, `room_tone`. Silence là lựa chọn. Low/Medium/High khác breadth và review quota, không hạ evidence floor.

## Giới hạn và bước kế tiếp
MSVC `cargo check` không link được vì máy thiếu `link.exe`, nhưng `cargo +stable-x86_64-pc-windows-gnu check -p cinecore-cli` và release build đã pass. `node --check` và 106 Python tests đã pass. Lần nâng tiếp theo phải thay từng beat yếu bằng footage đã quan sát/rights-checked, chạy `studio-reel` → `reference-compare` → `watch-critic` → `quality-loop` → `studio-check`. Log dài ở `work/handoff/logs/`.




## Latest demo 28/12/2026
- v33 sample recut: `outputs/CineCore-hook-remake-v33-sample-recut/review.mp4`.
- Picture uses 45 source-observed shots aligned to `outputs/Hook-60s.en.srt`, preserving the user's source performance audio at -1.2 dB gain.
- Technical verification: 60.000 s, 1920x1080, 24 fps, stereo 48 kHz. `reference-compare` REVIEW 52.91 is expected for an independent recut. `sound-critic` score 89.4, true peak -1.19 dBFS, with the premix stem warning retained.
- `outputs/CineCore-hook-remake-v33-sample-recut/contact.jpg` is the visual review sheet.

## Latest selected demo 28/12/2026
- v34 sample recut: `outputs/CineCore-hook-remake-v34-sample-recut/review.mp4`.
- Self-critique changed v33's 45 decisions to 36, added purposeful close-ups and reduced pacing drift. Reference compare improved from 52.91 to 58.46.
- Technical verification: 60.000 s, 1920x1080, 24 fps, stereo 48 kHz. Source performance audio is retained at -1.2 dB gain, true peak -1.19 dBFS, no clipped samples. Sound critic score 89.4. Premix stem warning remains intentional.
- `outputs/CineCore-hook-remake-v34-sample-recut/contact.jpg` is the visual review sheet.

## Audio audition 28/12/2026
- v35 source-separated audition: `outputs/CineCore-hook-remake-v35-source-stems/review.mp4`.
- It keeps v34's 36-shot picture and uses the audited four-bus mix from `work/hook/v19-source-stems.quality-loop.json`.
- `sound-critic` PASS 95.96, true peak -1.83 dBTP, LRA 4.4 LU, mono-safe. `reference-compare` REVIEW 52.51 because audio DNA intentionally differs from the original premix. High packet is in `outputs/CineCore-hook-remake-v35-source-stems/audio-review-packet-high/`.

## Audio correction after user review 28/12/2026
- User correctly flagged that v35/v37 still sounded like the source. Diagnosis: those versions kept the original voice performance, source-derived timing and a quiet/failed music bed, so technical stem separation did not create a new creative sound language.
- v37 is not promoted. Its `bed-side.wav` was silent, so the mix had no real new music.
- v38 added a procedural score in `work/hook/v36-score.wav` and passed the quality loop at 98.85, but its master remained very close to mono (stereo correlation 0.9984) and the score was still too recessed.
- v39 was an intermediate audio demo and is superseded by v40. It keeps the original voice performance for intelligibility, while using `work/hook/v39-score.wav`, authored impact/riser/punch cues, wider stereo motion and deliberate all-bed drops. Quality loop PASS 98.14, integrated loudness −16.1 LUFS, true peak −1.8 dBTP, LRA 4.0 LU, stereo correlation 0.9223, speech headroom 7.26 dB.
- v39 render: `outputs/CineCore-hook-remake-v39-new-production-mix/review.mp4`. Visual contact sheet: `outputs/CineCore-hook-remake-v39-new-production-mix/contact-sheet.jpg`. Reference compare remains REVIEW 52.86 because this is an independent recut, not a copy of the long source.
- Limitation: this environment has no audio-capable model for human audition. The packet and metrics are evidence for Claude, ChatGPT, Antigravity or a local multimodal reviewer. Do not describe the render as human-listened here.

## Creative audio gate 28/12/2026
- `workers/sound_critic.py` now accepts optional `creative_gate` in a sound plan. It checks non-voice layer diversity, stereo width, designed pause count and optional correlation against a source reference. This is intentionally separate from loudness and stem checks.
- The v39 plan enables the gate against `v20-original.wav`. Current report `work/hook/v39-creative-critic.json` passes with roles `music`, `room_tone`, `sfx`, source correlation `0.8036`, stereo correlation `0.9222` and ten pause windows.
- Both CineCore skill copies and the MCP sound-critic description now require this gate when a production mix is intended to replace a source premix.
- Regression suite remains **95 passed**.

## Sample-bank score pass 28/12/2026
- v40 supersedes v39 as the preferred audio demo. It uses the local sample bank at `work/auditions18/Samples` through `cinematic_score.py --sample-dir`, instead of the mallet fallback used in v36/v39.
- v40 render: `outputs/CineCore-hook-remake-v40-sample-bank/review.mp4`.
- Quality loop PASS 97.80. Sound critic PASS 97.81. Integrated loudness −16.1 LUFS, true peak −1.8 dBTP, LRA 3.8 LU, stereo correlation 0.9417.
- Creative gate reports source correlation 0.7891, non-voice roles `music`, `room_tone`, `sfx`, and ten designed pause windows.
- Reference compare is REVIEW 53.61. That gate is intentionally picture-drift evidence and does not override the audio pass.
- `work/hook/v40-score-plan.json` records 46 available samples and the selected phrases. The factory should always prefer a reviewed local sample bank before the mallet fallback.
- `audio_strategy.py` now emits a ready-to-bind `creative_gate` whenever a coherent source premix is detected. The agent can carry that config into a production-mix plan instead of forgetting to test creative distance.
- The v40 post-render sound-critic now audits the ten baked pause windows and creative gate together. Final `sound-critic.json` is PASS 97.81 with `creative_audio=true`.
- Regenerated the v40 High audio packet at `outputs/CineCore-hook-remake-v40-sample-bank/audio-review-packet-v2/` after updating the post-render plan with baked silence windows.

- Baseline evidence: applying the v40 creative gate to `v20-original.wav` returns `pass=false`, reference correlation `1.0`, peak failure and missing designed drops. The same gate on v40 returns `pass=true` and correlation `0.7891`. This is the concrete regression test for the user’s “it still sounds like the original” observation.
- Voice polish experiment v41/v42 was tested and not promoted. The broadcast chain flattened the program to LRA 2.7 LU, and the lighter chain left only 3.89 dB minimum speech headroom. v40 keeps the more stable 3.8 LU LRA and 6.65 dB headroom. This is an example of the loop rejecting a technically passing but lower-ROI change.

## Hybrid source-texture pass 28/12/2026
- v43 adds a `diegetic` source-separated SFX stem from `work/bandit/hook/sfx.wav`, limited to observed windows with gain automation. It does not retain the entire source premix.
- v43 render: `outputs/CineCore-hook-remake-v43-hybrid-source-texture/review.mp4`.
- Quality loop PASS 97.68. Post-render sound critic PASS 97.72. Integrated loudness −16.0 LUFS, true peak −1.8 dBTP, LRA 3.7 LU, stereo correlation 0.9436.
- Creative gate PASS with roles `diegetic`, `music`, `room_tone`, `sfx` and source correlation 0.8279.
- `sound_editorial.py` now supports `source_texture=true` for a reviewed non-speech source window. This keeps the useful production texture without silently importing a full premix.
- v40's creative gate now compares the backing bed with the source reference when a bed file is available. Its reference correlation is 0.0015. v43's is 0.1298. This avoids letting retained voice dominate the creative-distance measurement.
- Source-texture check: `work/bandit/hook/sfx.wav` is 10.1 dB quieter than the separated speech stem and has speech correlation 0.0136, so v43 uses it as diegetic texture rather than a second narrator. This is signal evidence, not a human audition.

## Vòng v44 dry sound và factory contract 28/12/2026
- User review xác định v43 hơi awkward khi bed đổi và music/SFX nghe có tính AI. V44 bỏ music hoàn toàn, giữ voice clock, room tone liên tục, source-separated diegetic texture với gain ramp chậm và chỉ hai cue Mixkit có provenance.
- Demo MP4 High 60 giây ở `outputs/CineCore-hook-remake-v44-dry-sound-final2/review.mp4`.
- Sound plan ở `outputs/CineCore-hook-remake-v44-dry-sound/v44-dry-sound-plan.json`. Quality loop PASS 97.79, −16.1 LUFS, −1.8 dBTP, LRA 4.4 LU, creative bed correlation 0.1798, bed stereo correlation 0.9413. Audio packet ở `outputs/CineCore-hook-remake-v44-dry-sound-final2/audio-review-packet-high/`, với rubric mới cho voice identity, breath và pause intent.
- Đã tải một bộ Mixkit free SFX có manifest và license note ở `work/CineCore/assets/sfx/mixkit/MANIFEST.json`. Chỉ dùng `2182-wood-hard-hit.mp3` và `166-fast-small-sweep-transition.mp3` trong v44. Các file còn lại là library cho audition, chưa tự động bind. Bộ music Mixkit được tải riêng ở `work/CineCore/assets/music/mixkit/MANIFEST.json` nhưng cố ý chưa bind vào v44 vì user muốn bỏ nhạc ở vòng này.
- `sound_critic.py` giờ đo stereo width trên backing bed khi có `--bed`, tránh để voice mono làm hỏng creative gate. Regression suite thêm coverage cho bed stereo. `audio_strategy.py` cũng đổi route mặc định từ procedural SFX sang licensed event-locked sample.
- `sound_reel_bridge.py` sửa `source_audio_intent=texture` thành `approved_source_texture`, giữ `keep_source_audio=false`, thêm `source_texture=true` và vẫn truyền candidate path. `python -m pytest -q work/CineCore` đạt 96 passed sau các thay đổi này.
- Hai skill CineCore và MCP instructions đã thêm material provenance, voice performance clock và text/GFX editorial layer. `factory_intake.py` giờ tạo stage bắt buộc `voice` và `text_gfx`, cùng gate voice performance và text safe area/contrast. Sơ đồ hợp đồng nhà máy ở `docs/CREATIVE_PRODUCTION_STACK.vi.md`. GFX smoke demo của title card và word-event ở `outputs/CineCore-hook-remake-v44-dry-sound-final2/gfx/titlecard-reveal.mp4`.
- Giới hạn vẫn giữ nguyên. Môi trường này chưa có model nghe được audio. Numeric gate và packet là thật, còn đánh giá cảm xúc cần Claude, ChatGPT, Antigravity hoặc listener đa phương thức.






- Vòng tiếp theo thêm `transition_gate` vào `sound_critic.py`, skill và MCP instructions. Gate đo delta dB hai phía của các điểm đổi bed, chặn đổi quá gấp và cho phép đánh dấu hit/SFX là intentional. V44 có 5 điểm texture, tất cả pass với giới hạn 4 dB.
- Bản promote mới nhất là `outputs/CineCore-hook-remake-v44-dry-sound-final3/review.mp4`, kèm `sound-critic.json`, `v44-quality-loop.json`, audio packet và GFX demo. `reference_style_compare` v43→v44 PASS 98.25.
- `factory_intake.py` giờ tạo stage bắt buộc `voice` và `text_gfx`, cùng gate voice performance và text safe area/contrast. Audio review packet mở rộng rubric cho voice identity, breath và pause intent.


- MCP contract test thêm kiểm tra instructions có voice performance clock, timed text/GFX layer và transition_gate. `test_mcp_contract.py` đạt 9 passed.

## Creative layer wiring verified 28/12/2026
- Follow-up audit found and fixed a real portability bug. `creative-layers` was present in the CLI and checkout MCP catalog but missing from the installed Studio skill allowlist, so portable `studio-mcp` rejected it. The allowlist now includes the command.
- The factory intake stage now names the enforced order `creative-layers → gfx`, and the operator guide tells agents to run it before `studio-reel`.
- Added the `creative-layers` command to the embedded Rust CLI. It validates the voice performance clock, word events, text safe area, contrast and motion reason before rendering.
- Rebuilt `target/release/cinecore.exe` with `stable-x86_64-pc-windows-gnu`. CLI smoke on `outputs/CineCore-hook-remake-v44-dry-sound-final3/gfx/creative-layers-input.json` returned `PASS` and wrote `outputs/creative-layers-cli-smoke.json`.
- MCP JSON-RPC smoke used the rebuilt binary via `CINECORE_BIN`. `tools/list` exposed `cinecore_creative_layers`, and `tools/call` returned `PASS`, writing `outputs/creative-layers-mcp-smoke.json`.
- Portable operator MCP smoke used `cinecore studio-mcp --profile studio` and returned `PASS` through the installed-skill parser, writing `outputs/creative-layers-portable-mcp-smoke.json`.
- `install-skill` smoke installed the skill for `claude`, `antigravity` and `codex` into isolated output folders. Each copied executable ran `studio-guide` with schema 1 and `planning_is_offline=true`. The Claude-installed copy also completed the portable MCP creative-layer call, writing `outputs/creative-layers-installed-skill-mcp-smoke.json`.
- Follow-up audit found `reference-compare` had the same installed-skill gap because its worker was only loaded from a checkout path. The Rust command now embeds `reference_style_compare.py` and `style_dna.py` as a fallback. A fresh installed Claude skill ran `reference-compare` and returned `PASS 98.25`, writing `outputs/reference-compare-installed-skill-smoke.json`.
- Text/GFX contract is now overlay-first. `render_mode` defaults to `overlay`, and `full_frame` requires `full_frame_reason`. The creative-layer smoke report records `overlay_layers=1`, `full_frame_layers=0` and `overlay_first=true` for the demo input.
- Regression suite now passes **106 tests**. `node --check work/CineCore/mcp/studio.mjs` passes. `cargo +stable-x86_64-pc-windows-gnu check -p cinecore-cli` and release build pass. The default MSVC toolchain remains unable to link because `link.exe` is absent. Rustfmt check is noisy on pre-existing unformatted files, so no repository-wide formatting rewrite was applied.
- `docs/CLI.md` was regenerated from the rebuilt binary and now documents all 108 CLI commands, including `creative-layers`.
- Both installed CineCore skills and the MCP operator instructions now explicitly run `creative-layers` before `studio-reel`, so voice/text/GFX cannot remain an undocumented side pass.

## HyperFrames text audit 28/12/2026
- Read the external checkout at `external/hyperframes` and recorded the evidence in `docs/HYPERFRAMES_TEXT_AUDIT.vi.md`.
- HyperFrames keeps captions separate from graphics, uses timed HTML clips with stable IDs, safe-area and fit-text checks, deterministic paused timelines and hard-kill exits. It also says a new video should not add captions unless requested.
- CineCore keeps the same useful contract at the planning layer: text is optional, overlay-first and requires `editorial_reason`. The current 4-second hook phrase is explicitly marked as an editorial hook, not a subtitle track.
- Reverified after the patch: **106 passed**, `node --check` PASS, GNU Rust check/build PASS, CLI creative-layer smoke PASS with `text_policy=optional`, `captions_allowed=false`, `graphics_layers=1`, `caption_layers=0`, `overlay_layers=1`, `full_frame_layers=0`, and portable `studio-mcp` JSON-RPC creative-layer smoke PASS. HyperFrames remains a High adapter only, not a core dependency.
- Negative CLI smoke at `outputs/creative-layers-caption-optin-smoke.json` returns `REVIEW` when a caption layer omits `captions_allowed=true`, proving transcript-derived captions are blocked by default.
- Đã đọc implementation của GSAP (`5e6c35f`), Anime.js (`271ec67`) và Remotion (`24a6068`). Bằng chứng và quyết định tích hợp nằm ở `docs/MOTION_REPOS_TEXT_AUDIT.vi.md`. Chỉ lấy frame clock cục bộ, seekable timeline, locale-aware split và token grouping cho High adapter. Không thêm React/Node runtime vào core.
- This gate is structural and numeric. Voice identity, emotional performance, text taste and awkward transitions still require an audio/visual-capable reviewer using the generated MP4 and review packet.

## Re-entry check · 29/12/2026
- Đọc lại handoff và chạy `studio-check --full` trên `work/longform-1229/after-plain-20-high` bằng bản dựng `a7aae96`.
- Kết quả giữ đúng cổng an toàn: `BLOCK`, với `footage_below_target:need_960000_more_ms_of_1200000` và `stale_or_modified_timeline:run_studio_plan_again`. Không có phim 20 phút độc lập nào được promote từ fixture này.
- Log đầy đủ ở `work/handoff/logs/reentry-studio-check-1229.log`. Bước tiếp theo là materialize nguồn đã được quan sát/quyền sử dụng, chạy lại `studio-plan`, rồi nối `studio-reel → watch-critic → quality-loop → studio-check`.
- Chạy lại `studio-plan --strict` tạo `work/longform-1229/reentry-plan-20261229-0539`. Plan mới bỏ lỗi stale revision nhưng vẫn `BLOCK` vì `video_ms=0`, `video_percent=0`, `distinct_video_origins=0`, thiếu `960000 ms` video và cả 20 phút cần review. Đây là bằng chứng hệ thống đang chặn đúng ở tầng materialization, không phải lỗi promote. Log `work/handoff/logs/reentry-studio-plan-1229.log`, tóm tắt `work/longform-1229/reentry-plan-20261229-0539/summary.json`.

## Audio critic correction · 29/12/2026
- Apollo pilot ở `work/creative-apollo` ban đầu bị `REVIEW 87` vì `sound_critic` dùng RMS −20,47 dBFS cho một reel dài đã có đo EBU R128 −16,5 LUFS. Đây là false negative của gate.
- Đã thử patch tăng `voice_gain_db`, nhưng quality loop cho thấy normalization giữ LUFS và RMS không cải thiện. Patch đó đã được loại bỏ.
- Cách sửa được giữ là truyền `integrated_lufs` từ `production_mix` sang `quality_loop` và `sound_critic`, dùng LUFS cho chương trình từ 8 giây trở lên, giữ RMS cho audition ngắn vì integrated LUFS không ổn định ở clip rất ngắn.
- Regression sau sửa: **115 passed**. GNU release build đạt. Apollo quality loop High `PASS 94`, −16,5 LUFS, −1,8 dBTP. Workprint ghép audio pass ở `work/creative-apollo/review-v3.mp4`.
- Đây vẫn là pilot độc lập 60 giây, chưa phải phim 20 phút và chưa được mô tả là đã nghe bằng người trong môi trường này. Log ở `work/handoff/logs/creative-apollo-quality-loop-v4-1229.log` và `work/handoff/logs/reentry-pytest-after-integrated-lufs3-1229.log`.

## Fresh-machine bootstrap and video-first default · 29/12/2026
- Added `python tools/install.py --full --client <HOST>` as the deterministic full-local install path. It creates the venv, installs all extras, runs `pip check`, probes torch/CUDA, warms local models, builds the binary, installs the selected skill and Studio MCP, builds SFX, runs doctor and example plan/check, and records every step in `install-report.json`. F5-TTS remains isolated in `.f5-venv` and is recorded as unavailable when incompatible.
- Beginner install prompts, README and release notes now point to this full bootstrap. The prompt remains short for new users while the detailed procedure lives in GitHub.
- New script-first projects now default to `no_photos=true`. Photos require explicit `--allow-photos` in CLI/MCP. This blocks the silent image-slideshow fallback when footage is missing.
- Verified at this milestone: Python **115 passed**, GNU Rust Studio **30 passed**, GNU release build passed, Node syntax check passed, and `git diff --check` passed. No real multi-GB model download was run in this workspace. Dry-run model contracts remain green.
- Long log: `work/handoff/logs/full-install-video-first-1229.log`.

## Agent brain routing · 29/12/2026
- Synced packaged and installed Studio skills and added an explicit agent-brain contract. Creative decisions use the strongest available multimodal model. A local/small model may parse/index/rank candidates but cannot silently be the final judge of story, irony, performance, image specificity, sound taste or emotional timing.
- Skill now separates director and adversarial-editor passes, requires a compact `director-review.json` per beat, and keeps a render `REVIEW` when the host cannot actually watch/listen. Numeric QC is not treated as emotional or creative certification.
- Verified at this milestone: Python **116 passed**, GNU Rust Studio **30 passed**, GNU release build passed, Node syntax check passed, and `git diff --check` passed.
- Long log: `work/handoff/logs/agent-brain-skill-1229.log`.
- Rebuilt the GNU release binary after the skill patch and installed a fresh standalone Claude skill in `work/skill-brain-smoke-1229-a`; the installed `SKILL.md` contains strongest-model routing, adversarial-editor review and `human_or_multimodal_review_required`.
- MCP studioInstructions now carries the same strongest-model, director/adversarial-editor and human_or_multimodal_review_required routing, so a connected host and the standalone skill share the same creative brain contract.

## Agent Reach source reach and public clip policy · 29/12/2026
- Read the local checkout `external/agent-reach`. High-ROI ideas are its channel capability registry, structured `{ok,result,error,hint}` envelope, bounded timeout, local session boundary, transcript-first triage, provider health codes and cache/resume of the same query revision. It does not replace exact-frame observation or editorial judgement.
- Added `workers/agent_reach_adapter.py`. It is optional, local-only and never calls Agent Reach Cloud or paid routes. It returns explicit `NEED_SETUP`, `TIMEOUT` and upstream errors, caches successful JSON for 24 hours and converts YouTube search results into untrusted CineCore candidates.
- Added `workers/source_reuse_policy.py`. When a reel sets `source_reuse_policy.enabled=true`, public-platform picture segments must be 5–10 seconds, adjacent cuts must switch origin and a repeated origin cannot reuse a contiguous or overlapping source-time interval. `studio_reel` rejects the plan before rendering. The policy is covered by four regression checks.
- Added `docs/AGENT_REACH_INTEGRATION.vi.md`, synced both skill copies and MCP instructions, and recorded Agent Reach in `docs/RESEARCH_EXTERNAL_REPOS.vi.md`.
- Verified after this milestone: **120 Python tests passed**, `node --check mcp/studio.mjs` passed and `git diff --check` passed. No YouTube download was promoted from a rate-limited request. Search found the likely exact opening source `bG_xdkGrwSA`, but yt-dlp returned `PLATFORM_BLOCKED`/HTTP 429 in this environment, so the Prada hook remains BLOCK until exact frames are materialized and witnessed.
- Adapter smoke without a local Agent Reach install returned structured `NEED_SETUP` with zero requests and `pending=true`, so the factory will not silently pretend that source reach happened.
- Fixed the packaged Rust path to embed `source_reuse_policy.py` beside `studio_reel.py`. Release build and an embedded CLI smoke both passed. The smoke intentionally rejected two adjacent YouTube-origin cuts with `public source origin repeats on adjacent cuts 0 and 1` before writing an output folder.
- Tightened the policy so an explicit `until_us` source interval is also required to stay within 5–10 seconds. Targeted Python regression is **5 passed** and the GNU release build passed. Latest pushed commit is `9bf3a7e` on `upgrade/edit-room`.
- Broadened the Prada source search with Agent Reach-style YouTube queries. `bG_xdkGrwSA` remains the strongest opening-scene lead but was rate-limited earlier. A 1080p `7xMAO-eBNOE` upload and a 720p `K6EqS5oVyio` upload were downloaded and contact-sheet inspected. They contain office, city, apartment and makeover material, but do not prove the exact bathroom morning-routine proposition. The `rAIOUO0plTc` “Wake up, six!” lead had only 360–480p variants or a 403 download. None was promoted to picks or used to fake the first beats.

## Stable old-prompt release contract · 29/12/2026
- The permanent beginner prompt remains unchanged and points to `main`. Future stable changes must be fast-forwarded to `main` before being described as installable.
- `tools/install.py --full` now performs a real CUDA tensor probe, installs the official cu126 Torch wheel on detected NVIDIA hosts (`CINECORE_TORCH_INDEX_URL` can select another official index), validates model warmup separately, creates fresh smoke folders, verifies a text-only `factory-intake`, and records `FULL_READY`, `DEGRADED` or `FAILED` plus Git revision and binary SHA-256.
- Existing personalized skills are preserved. The verified replacement is staged under `.local/staged-skills/<HOST>` and the report says `DEGRADED` until the host switches. This avoids overwriting user edits while keeping the old prompt usable on upgrade.
- Verified in this workspace: 125 Python tests, GNU Rust check/release build, Node syntax check, diff check, full extras install, real CUDA tensor `4.0`, SFX pack, doctor, example plan/check and text-only intake smoke. Model downloads were intentionally skipped for this local smoke, so it is not a full model readiness proof.
- Long log: `work/handoff/logs/full-install-cuda-staged-1229.log`.

## Full local model warm · 29/12/2026
- A real full install with model warm completed on the workspace. Torch is `2.14.1+cu126`, CUDA 12.6, RTX 3070, tensor probe `4.0`.
- All five required local models are `ready`: SigLIP2, GroundingDINO tiny, SAM2.1 Hiera tiny, Depth Anything V2 Small and faster-whisper small. Extras and `pip check` passed. The model report is `work/CineCore/.local/model-warmup-report.json`.
- SFX, doctor, example plan/check and text-only factory intake passed. F5-TTS was skipped after its separate research resolver was interrupted. The active personalized skill was preserved and the new skill remains staged, so `install-report.json` correctly says `DEGRADED` rather than claiming a complete host switch.
- Long log: `work/handoff/logs/full-model-warm-1229.log`.

## Stable old-prompt contract · 29/12/2026
- Added `_old_prompt_contract` to `tools/install.py`. `--full` now refuses to proceed when the public beginner prompts, full extras, local model warmup, MCP files, packaged skill or mirrored `.agent` skill are missing or inconsistent.
- Added `tests/test_beginner_install_contract.py::test_full_installer_is_the_only_release_path_for_the_old_prompt` and `docs/STABLE_OLD_PROMPT_CONTRACT.vi.md`. Future features must be reachable from the unchanged beginner prompt and must be fast-forwarded to `main` before being described as installable.
- Verified targeted installer and prompt tests **8 passed**, full Python suite **126 passed**, `git diff --check` passed, and the old-prompt bootstrap command completed its contract, CUDA, MCP, SFX, plan/check and text-only intake steps.
- The latest local smoke report is `DEGRADED` only because the active personalized skill was preserved and this verification used `--skip-models --skip-f5`. CUDA runtime is `ready` with tensor sum `4.0`; the replacement skill is staged under `.local/staged-skills/codex`.
- Long log: `work/handoff/logs/stable-old-prompt-contract-1229.log`.
- Follow-up check also requires the first copy-paste block in `START_HERE.vi.md` and `START_HERE.md` to match the canonical beginner prompt. The rerun returned exit `0`, contract `ready`, CUDA `ready`, text intake `ready`; overall `DEGRADED` remains expected because the personalized skill was preserved and optional steps were skipped.

## Picture baseline and public clip policy · 29/12/2026
- Visual audit compared `outputs/Hook-60s-recut-SourceAudio-High.mp4` with v39/v40/v43/v44 at matching five-second contact-sheet intervals and with Style DNA. SourceAudio keeps the stronger picture baseline with 50% close-up ratio and 49 editorial decisions. v39–v44 reuse a 36-decision plan with 31.2% close-ups. Against SourceAudio, the v39/v44 picture drift is `shot_size_cu=-0.188`, `climax_avg_shot_ms=-853` and Style DNA score `63.47 REVIEW`.
- Root cause is a loop contract bug. Sound iterations were allowed to promote while picture comparison remained REVIEW, and the v39/v44 plan was already a weaker picture plan. Added `reference-compare --picture-lock` and MCP `picture_lock` forwarding. It BLOCKs a lost close-up grammar, a shortened climax rhythm or a large cut-rate drop. Content review still judges story meaning, irony, action/reaction and payoff with a multimodal viewer, not frame identity.
- Created a local proof-of-concept mux at `outputs/Hook-60s-recut-SourcePicture-v44Sound-High.mp4`. Its H.264 video stream hash is identical to SourceAudio while its audio comes from v44, proving sound iteration can preserve the better picture baseline.
- Public-platform reuse now enforces 1–10 second segments, a maximum 5 second average, non-adjacent origin changes, non-overlapping source intervals, observed source duration and rejection when a public source file is consumed in full. One source can still contribute multiple separated segments.
- Verified **132 Python tests passed**, targeted source/MCP/picture tests passed, GNU Rust check/release build passed, Node syntax checks passed, and CLI picture-lock smoke returned `BLOCK` on v39 against SourceAudio with the expected two picture regression reasons.
- Long log: `work/handoff/logs/picture-baseline-reuse-policy-1229.log`.
- A repeated old-prompt upgrade exposed and fixed a stage collision. `tools/install.py` now creates a unique `.local/staged-skills/<HOST>-<revision>` folder on every upgrade, preserving older rollback stages without blocking the new one. Rerunning the full prompt flow returned exit `0`, `old_prompt_contract=ready`, `rust_binary=ready`, `mcp_profile=ready`, `sfx_pack=ready`, `plan_smoke=ready`, `check_smoke=ready`, `text_intake_smoke=ready`, with the expected `DEGRADED` status only for the preserved active skill and skipped optional F5/models.
- Final post-push verification on `c2e872e3b4dd7fca1c6f23df89c49195c11d0932` also exited `0`. The report records `old_prompt_contract=ready`, `rust_binary=ready`, CUDA `ready`, MCP/SFX/plan/check/text `ready`, and a fresh staged skill at `.local/staged-skills/codex-20261229-164049-67938523e770`.

## Chống lặp cảnh & Prada · 30/12/2026
- Baseline `12a3ef7` lọt A/B/A khi thiếu cờ, chỉ điền URL vào source hoặc dùng clip local. Mã cảnh tự chọn không đủ. Xem `work/handoff/logs/scene-baseline-1230.log`.
- Đính chính v3. Video 1.710 khung hình ở 30 fps (57 s), âm thanh 59,978 s. Hai lần lấy hành động đánh răng ở 10–13 và 13–16 s chạm nhau. Không dùng v3 làm chuẩn. Lời thoại phỏng vấn gốc đã xác định khoảng 6,3–14,8 s trong b2f2Kqt_KcE bằng Whisper cục bộ.
- Tìm được cảnh Andy lau gương, đưa bàn chải lên miệng trong Final Trailer 2026, bản RT Vhwiv3T2Tslu khoảng 26,3–27,3 s. Dải ảnh ở `work/prada-hook-1m/probe/mirror-26frame.jpg`. Không cần thay bằng thẻ chữ.
- Lần đầu sửa bộ chọn và renderer. 31 bài Rust contracts và 11 bài Python nguồn đạt. Smoke trên checkout nhận hai cảnh khác nhau và từ chối A/B/A mã hóa lại. Chưa kiểm bản đóng gói.
- Doctor cũ dùng Python hệ thống ở skill, dù checkout có venv. Đã thử Codex riêng qua stdio MCP với binding của full install. Doctor thấy đúng venv và cache, intake TXT và smoke cảnh đều đạt. Log `scene-hostA-1230-codex.log`.
- Hai nguồn công khai khác nhau cùng cảnh Miranda nhìn qua kính. b2f2Kqt_KcE 57,47 s và RT 9p9OSI0M2KFO 7,50 s. Bản dò đầu bỏ lọt do viền/chữ, sai khác RGB thu nhỏ 18,7 về 1,5 nếu lấy giữa khung. Hai phản ứng ở cùng bàn sai khác 10–16. Mẫu ở `work/prada-hook-1m/probe/replay`.
- Đã chặn đúng cặp này và nhận cả hai phản ứng khác ở Low/Medium/High. Mẫu 20 phút tổng hợp 300 cảnh, 28.800 khung, sạch qua 1,77 s quét, lặp lệch 3 frame bị chặn ở cảnh 0/299 sau 1,78 s trên proxy 160×90. Không suy rộng tốc độ sang 1080p. `work/longform-1230/bench.py` và log `scene-longform-1230.log`.
- Mẫu 1080p thật 19:16,91 đọc và lập chỉ mục 27.738 frame trong 15,82 s, đo một dải liên tục nên chưa tính đối chiếu giữa các cảnh.
- Demo `outputs/Prada-60s-v4/review.mp4` qua studio-reel High. 1.440 hình 24 fps, 1080p, cả hai track đúng 60 s, stereo 48 kHz, decode đủ. 19 quyết định, 20 khoảng nguồn gồm 2 tấm gương, 12 nguồn, TB 3,05 s. Nguồn cũ 640×480, cảnh gương mới giữ hình để so; VO Kokoro tiếng Anh rút nhẹ, phỏng vấn gốc ~9 s, Mixkit, không nhạc. Whisper cửa sổ riêng nhận đủ hai vai. Không tự chứng nhận nghe hay hoặc quyền phát hành.
- Sửa quality-loop khi dùng layers bị thay đường dẫn thành WindowsPath, critic bỏ qua thoại. 8 kiểm thử âm thanh đạt. Chi tiết ở `work/prada-hook-1m/edit`. Chú ý nối H.264 thiếu tag màu gây FFmpeg tạo lại filter ở 14,71 s. Kiểm lại sau sửa.
- Bản cũ giới hạn cả lượt ở 24 yêu cầu, 20 phút chỉ phủ 24/300 nhịp. Sau sửa Rust Studio 31 test đạt. Discovery giả lập một phút 24 yêu cầu, 96 URL, 15 nhịp. Hai mươi phút 480, 1.920, 300. Thiếu phút 9 chỉ đúng phút 9. Dùng chung hai URL trả cả 20 phút về tìm lại. Xem work/longform-1230/search-{before,v1}.json. Chưa chứng minh chất lượng phim bằng số URL.
- Người dùng duyệt v4. Không ghi đè bản chuẩn. SHA-256 FF9DABBD…545473A2E, lưu work/prada-hook-1m/edit/accepted-v4.json. Tìm metadata thực ra đúng b2f2Kqt_KcE, nối URL và beat tới 1 video đã có mà không tải lại. 27 bài search/acquire/MCP đạt.
- studio-find offline trên RTX 3070, 8 clip, 409 mẫu. Không cung cấp thời điểm, model đưa lau gương 26,25 s và đánh răng 27,25 s lên đầu V6. Bỏ khung đen, thử avoid để hạ cảnh máy quay hậu trường, 8/8 cache hit. Xem work/longform-1230/find-directed-3. Đầu mối REVIEW, cần quan sát hành động thực.
- Hồi quy 20 phút, 300 nhịp, 5 mode. Phim có đủ quan sát và 20 duyệt đạt, thay 15 nhịp phút 9 bằng ảnh đã duyệt -> 95% footage toàn phim nhưng BLOCK, tìm lại đúng 15. Lặp hành động đầu ở nhịp 300 bị chặn. Log rust-long-3-1230.
- Tech-709-1 trong work/prada-hook-1m: giải mã từ đầu duy nhất cut 6 vì seek H.264 lỗi mmco ngay cả khi FFmpeg trả 0. 1.440 frame BT.709, 0 đổi tag thay vì 1. SSIM min 0,992184 toàn bộ frame, tiếng AAC trùng hash, 4 hash v4 gốc giữ nguyên. Không thay v4.
- Gói release thử số 1 qua 151 Python, standalone 30 phút/180 beat/360 truy vấn và 6 chương. Bản Claude cô lập tìm mẫu bằng CUDA và CPU. Cài full Codex hồ sơ thử, cache cũ, FULL_READY gồm 5 model, 19 SFX có hash, F5 library, MCP stdio, scene + frame smoke. Chưa phải clone sạch, chưa push. Xem full-check-1-1230.log.

## Tìm tiếp và xem lại · 30/12/2026
- Mô phỏng 100.000 URL. Chỉ mục có đủ tổng nhưng 13 phút hụt 5 URL mỗi phút, nên báo thiếu. Khi dừng sau 137 yêu cầu thành công rồi chạy lại, 137 được dùng lại, 4.863 mới, 100.000 URL duy nhất. Xem `work/handoff/logs/scale-v2-1230.log`. Số 102.740 ở v1 do đặt lại ngân sách, không dùng làm chuẩn.
- Lượt 24 × 16 kết quả không thể đạt 500 URL/phút trong một lần. `yt-focused.json` không tìm được hành động lau gương theo tiêu đề. Chạy tìm cảnh độc lập qua 20 mô tả bằng kho Prada, không đưa mốc nguồn vào câu hỏi. Bảo toàn v4.
- Thử thật 15 cụm từ công khai cho kịch bản 7:08. YouTube phản hồi 15/15, 61 URL đủ điều kiện từ khóa, 5 nhịp trống. Tách danh sách mở xem, thấy trailer hãng ở nhịp 1. Không tự chấp thuận. Xem `work/longform-1230/script-pass1.json`.
- High, 16 video địa phương, 8.635 mẫu. 20 mô tả ban đầu tìm trúng đúng tệp và trong khoảng v4 ở top 5 là 3/20, sau sửa mô tả bằng quan sát v4 là 14/20, top 1 là 5/20. Đây là kiểm thử có đáp án, không đại diện kịch bản lạ. `work/longform-1230/audit_v4.py prada-h1 prada-h2`.
- Trước/sau có hướng trên cùng dữ liệu nâng top 1 từ 5 lên 10, top 5 từ 14 lên 16. Hai cặp trùng gợi ý ở 8/15 và 10/11. Preview 84,61 MiB tốn 106,21 s tạo sau khi có chỉ mục, cùng đầu vào 11,18 s, trang kế 11,22 s. Không trùng thời điểm cùng file trong hai trang. Xem `prada-preview-1230.log`.
- Lấy video-only bản công khai chính thức PMd1at7OwiE qua pick được duyệt. 16.105.204 byte, FFprobe 1920×1080, không audio. Tìm đúng động tác lau gương 26,375 s từ 453 mẫu mà không cung cấp mốc. Hai gợi ý sai bối cảnh còn ở REVIEW. `work/longform-1230/trailer-find-1/context-001.jpg`. Không cấp quyền phát hành.
- Mốc công khai mô phỏng ý đồ cho 20 phút, mỗi phút 1 hành động, 2 cụm tìm. 40 phản hồi thật, 535 URL, 165 khớp metadata, thiếu so sánh ở 1/7/15/18/20. Thay bộ lọc, thêm 13 cụm, dùng lại 40 lượt, 650 URL, 182 khớp, thiếu 1/15. Chưa phải video 20 phút hay đạt mục tiêu 10.000. Xem `public-20-pass{1,2}.json`.
- Cùng một atom A được dùng ở hai cửa sổ cách nhau có cảnh B ở giữa. Trước chỉ 6/9 s, sau 9/9 s. Chặn lặp hành động, cắt sát/trùng nguồn và hai URL cùng video liền nhau. 33 hợp đồng Rust đạt cùng các gói IR, critic, solver và studio. Xem `public-takes-1-1230.log`, `rust-core-claims-1230.log`.
- Thử 9 pick ảnh động thật. 6 nhận, 3 bị 403. Trước sửa, tìm khung ở 3.844 mẫu cho sai phim ở 5/15/16 (đặc biệt #15 khán giả rạp thay đôi đi dạo). Sau ràng buộc receipt theo SHA và nhịp, cả ba trống đúng, sáu còn lại phải so sánh. `real-find-h{1,2}/matches.json`. Tìm phương án khác, nhận thêm ba file cho 5/15, hai 403. Build Rust release 2 đạt.
- Kokoro tiếng Anh ở local có checksum weights. Nghe thử WAV và đo 3,171 s, hai câu. Chưa xác nhận máy mới. `voice-probe-1`.
- `real-find-h3` và `h4` tìm được lên phim 35 mm, đôi trong công viên (đang đứng, chưa đi, xem park-30-57.jpg) và khoang tàu Moonshot. 3 nhịp có hình thay nhưng chưa tự duyệt. 42 Rust Studio đạt sau gắn tìm kiếm vào receipt. Binary 3 chạy smoke thật với giọng Anh và CUDA.
- Cổng chống bỏ phút qua CLI. 20 file testsrc2 cục bộ, 300 nhịp, 1.500 quan sát giả lập, truy vấn catalog → acquire → plan → check. Đủ PASS, xóa riêng bằng chứng tìm của phút 20 chặn đúng phút 20, giữ riêng phút 1 chặn 285 nhịp từ 2–20. `smoke-search-2-1230.log`. Đã thêm vào full install, chưa chứng minh trên máy vật lý khác.
- Xác minh native CLI trong hồ sơ Windows riêng. Antigravity 1.5.5 đọc ~/.gemini/config/mcp_config.json và hướng dẫn https://antigravity.google/docs/skills/ dùng ~/.gemini/config/skills/. Đổi cả CLI + full installer, tôn trọng CLAUDE_CONFIG_DIR. Bản cài đồng bộ MCP ứng dụng qua công cụ chính thức khi chưa có mục cinecore, giữ mục tùy chỉnh.
- Chạy `work/longform-1230/hosts.py` trên release 4 qua 3 hồ sơ Codex/Claude/Antigravity, giữ mục MCP thử có sẵn, cùng qua smoke 20 phút kể cả ghi chú sao chép và phương án loại có lý do, MCP stdio, video, CUDA, Kokoro. 30 phút/180 nhịp/6 chương riêng đạt, bắt thiếu cảnh. 43 Rust Studio đạt. Log `studio-clients-1-1230.log`, `studio-host-4b-1230.log`. High cho dự án mới. XHigh/Max mở sau final_review gắn bản cắt, không tự duyệt.
- SRT thật 213 dòng, 428.495 ms từ `subtitles (1).srt` vào `real-intake-1`. Đủ mốc nhưng chưa có ý đồ cảnh nên BLOCK đúng. Kiểm 100k đầu mối mô phỏng ngắt tại 137 đạt lại. Thời gian tìm kho 100k bỏ qua lọc chủ thể 25,5 s → 7,08 s khi lọc trong FTS, đúng cùng phân bố, vẫn thiếu phút 8–20. `scale-v3-1230.log`, `scale-local4-1230.log`.

## Kiểm tra bản cài và nguồn · 30/12/2026
- Sửa hướng dẫn hai ngôn ngữ để dùng lại lệnh full khi cập nhật, giữ nguyên prompt. Smoke chữ gọi bản skill chờ chuyển, kiểm High mặc định. 232 Rust workspace và 158 Python đạt, node --check đạt. Xem `rust-workspace-1-1230.log` và `python-all-1-1230.log`. Chưa thử clone sạch.

## Privacy-aware search and fresh install · 30/12/2026
- 164 Python tests and the full Rust workspace passed after adding a minute-context handoff, public-plan privacy guard, receipt-scoped frame search, public-response verification and same-beat retry leads. Logs `python-all-2-1230.log`, `rust-workspace-2-1230.log`, `targeted-after-minute-1230.log`.
- `studio-check --minute N` now returns the whole local thought around a minute, before/after lines, action status and comparison gaps. New projects remain High. Rust/MCP operator points to the weakest minute first.
- Draft `video-queries.json` is marked `local_only`. Online discovery rejects it unless the agent writes a separate approved public-term plan. This prevents private narration, names or quotes from going to a provider.
- Frame search now restricts local receipt digests even when a receipt has unassigned local footage, gives every public response a source-job check, and reports replacement candidates for the same failed beat. Action sheets contain one-second-before, center and after frames for every ranked option.
- Fresh full install attempt downloaded six models, CUDA Torch and all extras, but the first run inherited empty `CINECORE_*` variables and failed only at skill probe. The installer now clears inherited runtime variables before `--full`; a manual isolated `install-skill` probe succeeds. A new clean clone test is still required after this commit.
- Đồng bộ production prompt, FOOTAGE và CLI docs với High mặc định, sweep tự mở rộng, public-plan riêng và `studio-check --minute N`. Contract cài đặt 14 test đạt sau cập nhật.
- Fresh full install reached all heavy steps ready but exposed a smoke-path bug: the text fixture was inside CineCore and correctly rejected by the skill guard. Moved the fixture to a system temp folder outside the engine. 13 install/prompt tests passed. The cached fresh clone needs one more full run with this fix.
- Native Codex MCP smoke exposed UTF-8 path corruption in a Unicode temporary profile. `_client_mcp` now verifies the just-created entry and repairs only that new CineCore section, preserving custom entries. 11 installer tests pass, including a mojibake regression.

## Fresh host smoke final · 30/12/2026
- Sửa helper `work/longform-1230/hosts.py` để gọi `tests/test_studio_reel.py` bằng `.studio-venv/Scripts/python.exe`, thay vì Python hệ thống. Đây là lỗi kỳ vọng của helper, không phải lỗi sản phẩm. Log `work/handoff/logs/studio-clients-clean-2e-1230.log`.
- Ba hồ sơ cô lập Codex, Claude và Antigravity đều đạt MCP native, giữ entry tùy chỉnh, tìm kiếm đủ 20 phút/300 nhịp, chống lặp, frame search CUDA và narration Kokoro. Mỗi hồ sơ được kiểm lại sau đăng ký. Đây vẫn là ba hồ sơ trên cùng máy Windows, chưa phải ba máy vật lý.
- Hồi quy sau mốc này đạt **166 Python tests** và **34 Rust contract tests**. Đã push atomic `e075bc8` lên cả `main` và `upgrade/edit-room`; hai refs remote cùng trỏ tới hash này. `external/` chỉ là clone tham khảo, không nằm trong commit.
