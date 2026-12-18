# CineCore

<p align="center">
  <img src="docs/showcase/cinecore-showcase-poster.png" alt="Poster giới thiệu CineCore" width="920">
</p>

<p align="center">
  <a href="https://github.com/bababyVN/CineCore/releases/download/showcase-2026-12-18/CineCore-76s-FullHD.mp4"><img src="docs/showcase/orbit-demo-thumbnail.jpg" alt="Xem demo CineCore tìm nguồn, chọn cảnh và dựng phim" width="920"></a>
</p>

<p align="center"><strong><a href="https://github.com/bababyVN/CineCore/releases/download/showcase-2026-12-18/CineCore-76s-FullHD.mp4">▶ Xem demo CineCore tìm nguồn, chọn cảnh và dựng phim — 76 giây</a></strong></p>

## Xem trên YouTube

Bấm thumbnail để xem showcase trực tiếp trên YouTube mà không cần tải MP4 về máy. Hai URL Market Street trùng nhau nên chỉ hiển thị một lần.

<table>
  <tr>
    <td align="center"><a href="https://www.youtube.com/watch?v=nrqTkDcdCsY"><img src="https://i.ytimg.com/vi/nrqTkDcdCsY/hqdefault.jpg" alt="CineCore v0.9.0" width="300"></a><br><strong>CineCore v0.9.0</strong></td>
    <td align="center"><a href="https://www.youtube.com/watch?v=KO48yMx47tM"><img src="https://i.ytimg.com/vi/KO48yMx47tM/hqdefault.jpg" alt="Those Who Stayed" width="300"></a><br><strong>Those Who Stayed</strong></td>
  </tr>
  <tr>
    <td align="center"><a href="https://www.youtube.com/watch?v=fIlDTrIDh4g"><img src="https://i.ytimg.com/vi/fIlDTrIDh4g/hqdefault.jpg" alt="The Shot That Moves" width="300"></a><br><strong>The Shot That Moves</strong></td>
    <td align="center"><a href="https://www.youtube.com/watch?v=mTbZc0oQw2k"><img src="https://i.ytimg.com/vi/mTbZc0oQw2k/hqdefault.jpg" alt="Market Street" width="300"></a><br><strong>Market Street</strong></td>
  </tr>
</table>


<p align="center"><strong>Source engine local-first cho dựng video có kiểm soát.</strong><br>
CineCore biến brief của agent thành kế hoạch cảnh, thời gian, âm thanh, nguồn và các cổng kiểm duyệt có thể xem lại.</p>

<p align="center"><a href="README.md">English</a> · <a href="#showcase">Showcase</a> · <a href="#giới-hạn-thiết-kế">Giới hạn</a></p>

> CineCore là công cụ dựng và quản lý nguồn. Agent giao ý đồ, giới hạn và các quyết định khó. CineCore thực thi kế hoạch, kiểm tra hợp đồng và lưu lại những gì đã xảy ra. Hệ thống không hứa rằng bản dựng tự động nào cũng là kiệt tác.

## Showcase

Đây là bộ phim ngắn tiếng Anh có thể kiểm tra được, tạo cho repository này. Các phim dùng giọng Kokoro chạy cục bộ, nhạc và hiệu ứng viết tại máy, phim lưu trữ công cộng, tư liệu NASA có ghi nguồn và đồ họa 3D nguyên bản.

| Phim | Dạng | Điều minh họa |
| --- | --- | --- |
| **An Orbit of Light** | 76 giây, 1920×1080, 24 fps | Một ca kiểm toán nguồn hoàn chỉnh và bản dựng tiếng Anh của Orbit |
| **Lines of Power** | 78 giây, 3D nguyên bản | Bàn cờ 25 cử tri cho thấy đường ranh giới ảnh hưởng ghế như thế nào |
| **The Missing Bar** | 78 giây, 3D nguyên bản | Giải thích shrinkflation bằng khối lượng và đơn giá |
| **Market Street** | 80 giây, tư liệu lưu trữ | San Francisco trước và sau năm 1906 |
| **Close to Transport** | 81 giây, hài | Lời dẫn và nhạc mới cho One Week năm 1920 |
| **The Shot That Moves** | 81 giây, điện ảnh | Cùng một cận cảnh đổi vị trí thì ý nghĩa đổi ra sao |
| **Those Who Stayed** | 83,5 giây, tri ân | Tư liệu Artemis I kể về những người đứng sau lần phóng |

Xem MP4 và phụ đề trong CineCore Short Films release tại https://github.com/bababyVN/CineCore/releases/tag/showcase-2026-12-18. Release có manifest nguồn cho từng phim. Tư liệu lịch sử và NASA vẫn giữ giới hạn chất lượng của nguồn. Bản hậu quả năm 1906 có độ phân giải thấp và được trình bày trung thực.

## Ba chế độ sản xuất

High dành cho phim chủ lực hoặc cảnh khó. Medium là mức mặc định có tỷ lệ chất lượng trên token tốt cho cá nhân. Low dành cho sản xuất hàng loạt với cảnh rõ ràng. Mode thay đổi độ sâu nghiên cứu và phản biện, nhưng không nới lỏng yêu cầu về bằng chứng, quyền và đồng hồ lời. Xem [hướng dẫn chi tiết](docs/PRODUCTION_MODES.md). Release có video minh họa ba mode mang tên `CineCore-Modes-Comparison-60s.mp4`.

## Quy trình

    brief + kịch bản + word clock
                 │
                 ▼
    chỉ mục nguồn cục bộ → các đoạn đã quan sát → agent chọn
                 │                                  │
                 └──── quyền + hash + ghi chú ◄─────┘
                                                    │
                                                    ▼
                 Studio plan → check → export → draft preview
                                                    │
                                                    ▼
                         timeline, cue sheet, phụ đề, audit

Các hợp đồng chính gồm đồng hồ hình, bằng chứng hình ảnh, đồng hồ giọng, bản đồ nhạc, cổng SFX, hồ sơ quyền và cổng release. Khi thiếu bằng chứng, mốc thoại, quyền hoặc bản đo âm thanh, CineCore giữ trạng thái chờ thay vì tự điền bừa.

## Cài đặt nhanh

    python tools/install.py --python-venv
    cargo build --locked --release --bin cinecore
    target/release/cinecore doctor

    target/release/cinecore studio-plan --project-dir examples/studio --out-dir .local/studio-plan
    target/release/cinecore studio-check --project-dir examples/studio --solved .local/studio-plan/solved.json

Xem docs/STUDIO.md, docs/CLI.md và ARCHITECTURE.md.

## Ranh giới với agent

CineCore là công cụ được agent sử dụng, giống source engine. Agent giao thể loại, ý đồ, proposition hình ảnh, giới hạn và các quyết định. CineCore chỉ chọn trong phạm vi đã khóa, báo lại ca khó và bảo toàn lịch sử quyết định. Người vận hành vẫn phải xem và nghe bản xuất thật.

## Chi phí và mô hình

- Lập kế hoạch Rust, hash, kiểm tra và giải timeline chạy cục bộ.
- Showcase dùng Kokoro 82M cho tiếng Anh.
- Blender, FFmpeg, Pillow, OpenCV, SciPy và SoundFile chạy cục bộ.
- Không cần dịch vụ tìm kiếm trả phí, mô hình cloud hay telemetry khán giả cho các ví dụ này.
- Chi phí thật phụ thuộc máy, lượng nguồn và mô hình cục bộ. Repository không cam kết phần trăm token cố định hoặc ngang studio trong mọi trường hợp.

## Quyền và ghi công

NASA được ghi nguồn và tuân thủ giới hạn không gợi ý NASA chứng thực. Phim cổ và A Trip Down Market Street Before the Fire dùng file lưu trữ thuộc phạm vi công cộng theo manifest. VSCO-2-CE dùng giấy phép CC0. Salamander Grand Piano ghi công theo CC BY 3.0. Kokoro ghi theo Apache-2.0. Kiểm tra manifest trước khi phân phối hoặc thương mại hóa.

## Giới hạn thiết kế

CineCore tạo ra bản dựng có nguồn, có dấu vết và có thể phản biện. Nó không tự bảo đảm gu thẩm mỹ, độ đầy đủ sự kiện, quyền pháp lý hay phản ứng khán giả. Khung hình đẹp vẫn có thể sai câu chuyện. Những trường hợp đó phải hiện rõ để agent và người dùng quyết định.

## Giấy phép

Source tree CineCore hiện chưa cấp giấy phép mở. Không mặc định rằng giấy phép của tư liệu cũng cấp quyền với code CineCore.
