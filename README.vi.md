# CineCore v0.10.0

**Chỉ có kịch bản?** [Xem hai tin nhắn mẫu](docs/START_HERE.vi.md) · [1. Cài mới hoặc thay bản cũ](docs/BEGINNER_INSTALL_PROMPT.vi.md) · [2. Gửi kịch bản](docs/BEGINNER_PRODUCTION_PROMPT.vi.md)

<p align="center">
  <strong>Source engine có nguồn kiểm chứng cho AI agent dựng video.</strong><br>
  CineCore lập kế hoạch cảnh, đồng hồ lời, âm thanh, quyền nguồn và bản xuất theo cách có thể xem lại.
</p>

<p align="center">
  <a href="https://www.youtube.com/watch?v=nrqTkDcdCsY"><img src="docs/showcase/youtube/v090.jpg" alt="Xem CineCore v0.9.0 trên YouTube" width="920"></a>
</p>

<p align="center"><strong><a href="https://www.youtube.com/watch?v=nrqTkDcdCsY">▶ Xem CineCore v0.9.0 · 76 giây</a></strong><br>
<a href="https://github.com/bababyVN/CineCore/releases/download/showcase-2026-12-18/CineCore-76s-FullHD.mp4">Tải bản Full HD</a></p>

<p align="center">
  <a href="README.md">English</a> ·
  <a href="https://github.com/bababyVN/CineCore/releases/tag/showcase-2026-12-18">Showcase release</a> ·
  <a href="docs/START_HERE.vi.md">Bắt đầu cho người mới</a> ·
  <a href="docs/RELEASE_0.10.0.md">Ghi chú v0.10.0</a> ·
  <a href="docs/STUDIO.md">Hợp đồng Studio</a> ·
  <a href="docs/PRODUCTION_MODES.vi.md">Năm mode sản xuất</a>
</p>

## Ba phim tiếp theo

Bấm từng thumbnail để xem trực tiếp trên YouTube. Thumbnail được lưu trong `docs/showcase/youtube/` để README vẫn hiển thị ổn định.

<table>
  <tr>
    <td align="center" width="33%"><a href="https://www.youtube.com/watch?v=KO48yMx47tM"><img src="docs/showcase/youtube/those-who-stayed.jpg" alt="Those Who Stayed" width="300"></a><br><strong>Those Who Stayed</strong><br><sub>Tribute · 84 giây</sub></td>
    <td align="center" width="33%"><a href="https://www.youtube.com/watch?v=fIlDTrIDh4g"><img src="docs/showcase/youtube/shot-that-moves.jpg" alt="The Shot That Moves" width="300"></a><br><strong>The Shot That Moves</strong><br><sub>Tiểu luận điện ảnh · 81 giây</sub></td>
    <td align="center" width="33%"><a href="https://www.youtube.com/watch?v=mTbZc0oQw2k"><img src="docs/showcase/youtube/market-street.jpg" alt="Market Street" width="300"></a><br><strong>Market Street</strong><br><sub>Tiểu luận lịch sử · 80 giây</sub></td>
  </tr>
</table>

## Showcase 3D

Hai video tham khảo này tập trung vào hình ảnh 3D và motion design. Bấm thumbnail để xem trực tiếp trên YouTube.

<table>
  <tr>
    <td align="center" width="50%"><a href="https://www.youtube.com/watch?v=OpPFo6nZ2Pg"><img src="https://i.ytimg.com/vi/OpPFo6nZ2Pg/hqdefault.jpg" alt="Showcase 3D Lines of Power" width="420"></a><br><strong>Lines of Power</strong><br><sub>3D / motion design · <a href="https://www.youtube.com/watch?v=OpPFo6nZ2Pg">Xem trên YouTube</a></sub></td>
    <td align="center" width="50%"><a href="https://www.youtube.com/watch?v=8doBwYbroX0"><img src="https://i.ytimg.com/vi/8doBwYbroX0/hqdefault.jpg" alt="Showcase 3D The Missing Bar" width="420"></a><br><strong>The Missing Bar</strong><br><sub>3D / motion design · <a href="https://www.youtube.com/watch?v=8doBwYbroX0">Xem trên YouTube</a></sub></td>
  </tr>
</table>

## CineCore là gì

CineCore là source engine local-first để AI agent sử dụng sau khi đã thống nhất brief. Agent giao ý đồ, khán giả, luật thể loại và các quyết định khó. CineCore biến chúng thành kế hoạch có nguồn chứng minh và giữ lại lịch sử quyết định.

- **Tìm nguồn** lập chỉ mục cục bộ cho video, tài liệu, nhạc và SFX.
- **Chọn cảnh** gắn proposition hình ảnh với đoạn nguồn đã quan sát và đúng câu hoặc chương.
- **Giữ đồng hồ dựng** bảo vệ mốc hành động, bằng chứng, trích dẫn và đồ họa, đồng thời cho phép giữ cảm xúc khi brief cho phép.
- **Lập bản đồ âm thanh** kiểm tra thời lượng voice, mood nhạc và dữ liệu loudness trước khi đặt SFX.
- **Lưu provenance và quyền** gồm nguồn gốc, ghi công, trạng thái và SHA-256.
- **Chặn bản xuất** bằng trạng thái `PASS`, `REVIEW` hoặc `BLOCK` khi còn thiếu nguồn, mốc hoặc quyền.

CineCore là công cụ cho agent. Nó thực thi và kiểm tra kế hoạch. Agent vẫn giữ vai trò định hướng sáng tạo, còn người vận hành phải xem và nghe bản cuối.

## v0.9.0 đã chứng minh điều gì

Video đầu trang là ca kiểm toán nguồn Orbit chạy cục bộ. Đây là một ca đo được, không phải tuyên bố CineCore đã hiểu toàn bộ Internet.

| Số đo | Kết quả |
| --- | ---: |
| Truy vấn được duyệt | 12 |
| Lượt xuất hiện sau xếp hạng | 524 |
| URL duy nhất sau loại trùng | 302 |
| Video được đưa vào kiểm tra | 24 |
| Tổng tư liệu đã kiểm tra | 23 phút 1 giây |
| Khung tổng quan và mẫu zoom | 382 + 955 |
| Cửa sổ ứng viên đã kiểm tra | 31 |
| Cửa sổ còn lại sau loại | 28 |
| Cảnh cuối | 9 |
| Hình cuối | H.264, 1920×1080, 24 fps |
| Âm thanh cuối | AAC stereo, 48 kHz, −14,9 LUFS |

Đọc [báo cáo kiểm toán Orbit](docs/showcase/orbit-audit.md) để xem đường đi của nguồn và giới hạn của phép đo. Lần chạy dùng bộ lập kế hoạch cục bộ, catalog công khai, FFmpeg, Blender và công cụ âm thanh cục bộ. Không gọi dịch vụ AI trả phí.

## Một project đi qua CineCore thế nào

```text
brief + kịch bản + word clock
              │
              ▼
chỉ mục nguồn → đoạn đã quan sát → quyết định của agent
              │                              │
              └──── quyền + hash + ghi chú ◄─┘
                                             │
                                             ▼
          Studio plan → check → export → draft preview
                                             │
                                             ▼
             timeline · cue sheet · phụ đề · audit
```

### Các hợp đồng chính

| Hợp đồng | Bảo vệ điều gì |
| --- | --- |
| Đồng hồ hình | Beat bám đúng câu, chương và thời gian nguồn đã duyệt. |
| Bằng chứng | Claim hình ảnh có cửa sổ nguồn đã quan sát. |
| Đồng hồ voice | Transcript, danh tính, vùng miền và phát âm có thể đo. |
| Bản đồ nhạc | Mood, LUFS, peak, downbeat, phrase và hard stop được ghi lại. |
| Cổng SFX | Onset không đè lên thoại và vùng bảo vệ. |
| Hồ sơ quyền | Nguồn gốc, ghi công, trạng thái và hash đi cùng bản xuất. |
| Cổng release | Quyết định nguồn, timing, voice hoặc quyền chưa xong sẽ chặn xuất cuối. |

## Năm mode sản xuất

Mode là ngân sách nỗ lực của agent. Mọi mode vẫn giữ bằng chứng, quyền, đồng hồ và cổng release.

| Mode | Dùng cho | Mục tiêu tham khảo mỗi video 30 phút | Ứng viên / beat | Nghiên cứu / phản biện |
| --- | --- | ---: | ---: | ---: |
| **Max** | Nghiên cứu khó hoặc thử nghiệm cần giá trị thông tin cao | 96M token, trần mềm 160M | 32 / 10 phương án | 6 / 6 vòng, luôn duyệt cuối |
| **XHigh** | Phim flagship sau định tuyến thích ứng | 48M token, trần mềm 80M | 18 / 6 phương án | 4 / 4 vòng, luôn duyệt cuối |
| **High** | Phim chủ lực, diễn xuất khó, sự kiện tranh chấp | 24M token, trần mềm 40M | 12 / 4 phương án | 3 / 3 vòng |
| **Medium** | Bản phát hành thường của cá nhân có trình độ | 6M token, trần mềm 10M | 6 / 2 phương án | 2 / 2 vòng |
| **Low** | Beat rõ và sản xuất số lượng lớn | 1,2M token, trần mềm 2M | 3 / 0 phương án | 1 / 1 vòng |

Đây là ngân sách lập kế hoạch, không phải hóa đơn của provider. Lập chỉ mục, ASR, đọc khung và render cục bộ nằm ngoài con số context. Xem [hướng dẫn mode](docs/PRODUCTION_MODES.vi.md).

## Cài đặt nhanh

Nếu bạn chưa rành công nghệ, bắt đầu ở [hướng dẫn Bắt đầu](docs/START_HERE.vi.md).
Bạn có thể gửi riêng một kịch bản và để agent nói chuyện, chốt ý đồ, xin phép tìm nguồn
rồi dựng từng vòng. Không cần có footage từ trước.

### Yêu cầu

- Python 3.11 trở lên
- Rust và Cargo với dependency đã khóa
- Node.js cho MCP server
- FFmpeg cho các stage media

### Cài mới và cập nhật

Dùng [cùng một tin nhắn cài đặt](docs/BEGINNER_INSTALL_PROMPT.vi.md) trong Codex, Claude Code hoặc Antigravity. Với dự án mới, CineCore dùng High. Nếu thao tác bằng dòng lệnh, chạy trong bản Git chính thức và thay `<HOST>` bằng `codex`, `claude` hoặc `antigravity`.

```text
python tools/install.py --full --client <HOST>
```

Kiểm tra `install-report.json` để biết trạng thái, đường dẫn `binary` và gói đang hoạt động. Bản đầy đủ kiểm tra phần cứng, sáu model cục bộ gồm Kokoro tiếng Anh, SFX, skill, MCP, kịch bản chữ, tìm khung, chống lặp và tình huống bỏ tìm ở cuối video 20 phút giả lập. Xác nhận kết nối sau khi nạp lại ứng dụng.

### Dựng từ kịch bản

[Gửi kịch bản](docs/BEGINNER_PRODUCTION_PROMPT.vi.md) trong thư mục dự án riêng. Khi được phép, agent tìm theo từng phút, mở video để so sánh hành động và ghi lại lý do chọn hoặc loại. Thiếu cảnh thì đổi cách tìm, tiếp tục từ lần trước. [Xem cách tìm và kiểm chứng cảnh](docs/FOOTAGE.md).

Nên tạo chỉ mục bằng chứng local trước khi agent chọn tư liệu:

```bash
<CINECORE_BIN> media-index \
  --input /duong/dan/media \
  --out /duong/dan/media/.cinecore/media_index.json
```

Chỉ mục gồm video, audio và ảnh, lưu hash cùng thông tin stream, rồi tái sử
dụng file không đổi. Stage này giữ media tại máy.

Chạy project metadata mẫu:

```bash
<CINECORE_BIN> studio-plan \
  --project-dir examples/studio \
  --out-dir .local/studio-plan

<CINECORE_BIN> studio-check \
  --project-dir examples/studio \
  --solved .local/studio-plan/solved.json
```

Trên Windows dùng `target\\release\\cinecore.exe`. Planner và checker mặc định không giải mã media, gọi model hoặc tìm web. Đọc media, ASR, tìm online và export là các stage phải bật rõ.

## Dùng với AI agent

CineCore có MCP server chạy local:

```text
command: node
args:    mcp/cinecore-mcp.mjs
env:     CINECORE_HOME=<checkout>
         CINECORE_MCP_MODE=studio
```

Profile plan mặc định loại `OPENAI_API_KEY` và `GEMINI_API_KEY` khỏi tiến trình con. Cloud AI chỉ bật qua biến môi trường rõ ràng. Profile `plan` dành cho lập kế hoạch và kiểm tra. Profile `all` thêm tool legacy và export.

## Chi phí và vận hành cục bộ

- Lập kế hoạch Rust, hash, check và giải timeline chạy cục bộ.
- Showcase dùng Kokoro cục bộ.
- Blender, FFmpeg, Pillow, OpenCV, SciPy và SoundFile xử lý motion, mix và export tại máy.
- Ví dụ đi kèm không cần paid search API, telemetry khán giả hoặc tỷ lệ token cố định.
- Chi phí thật phụ thuộc lượng nguồn, model local, GPU, lưu trữ và thời gian render.

## Giới hạn được công khai

CineCore có thể tạo bản dựng có nguồn, có dấu vết và có thể phản biện. Nó không tự bảo đảm gu thẩm mỹ, độ đầy đủ sự kiện, quyền pháp lý hay phản ứng khán giả. Nguồn có thể tải được vẫn có thể sai về nghệ thuật. Khung hình đẹp vẫn có thể không phục vụ câu chuyện.

Showcase là bằng chứng về workflow đang chạy. Nó không phải cam kết rằng mọi project không giám sát đều đạt chất lượng studio.

## Tài liệu

- [Hợp đồng Studio](docs/STUDIO.md)
- [CLI reference](docs/CLI.md)
- [Ba mode sản xuất](docs/PRODUCTION_MODES.vi.md)
- [Roadmap ROI](docs/ROADMAP_ROI.vi.md)
- [MCP server](mcp/README.md)
- [Showcase demos](docs/demos/README.md)
- [Kiểm toán nguồn Orbit](docs/showcase/orbit-audit.md)
- [Ranh giới acceptance](docs/ACCEPTANCE.md)
- [Prompt cài đặt cho người mới](docs/BEGINNER_INSTALL_PROMPT.vi.md)
- [Prompt all-in-one cài toàn bộ CineCore](docs/INSTALL_ALL_PROMPT.vi.md)
- [English installation prompt](docs/BEGINNER_INSTALL_PROMPT.md)
- [English all-in-one installation prompt](docs/INSTALL_ALL_PROMPT.md)
- [Prompt sản xuất video 20–30 phút cho người mới](docs/BEGINNER_PRODUCTION_PROMPT.vi.md)
- [English 20–30 minute production prompt](docs/BEGINNER_PRODUCTION_PROMPT.md)

## Quyền và giấy phép

Tư liệu NASA được ghi nguồn và không gợi ý NASA chứng thực. Phim lưu trữ và tư liệu San Francisco giữ điều khoản trong manifest nguồn. Sample âm thanh và voice có giấy phép riêng. Hãy kiểm tra manifest trước khi phân phối hoặc thương mại hóa.

Source tree CineCore hiện chưa có giấy phép open source. Xem [LICENSE](LICENSE) và manifest asset trước khi sao chép hoặc phân phối code hay media.
