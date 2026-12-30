# Cài mới hoặc thay bản CineCore cũ

Mở [Codex, Claude Code hoặc Antigravity](START_HERE.vi.md#dán-tin-nhắn-ở-đâu) trên máy tính. Chọn thư mục cho video rồi **sao chép duy nhất khung này vào ô chat**. Bạn chưa cần gửi kịch bản hay tải phần mềm dựng phim.

```text
Cài CineCore mới nhất cho ứng dụng này theo prompt chi tiết trong
https://github.com/bababyVN/CineCore/blob/main/docs/BEGINNER_INSTALL_PROMPT.vi.md
Đây là máy mới. Hãy tự đọc và chạy toàn bộ luồng cài đầy đủ trong file đó,
gồm GPU/CUDA, extras, model local, SFX, MCP, skill và smoke test bằng kịch bản chữ.
Không dùng dịch vụ trả phí hay upload dữ liệu. Tự làm, chỉ hỏi quyền admin hoặc license bắt buộc.
Xong báo trạng thái, đường dẫn và cách gửi kịch bản.
```

**Nếu đã cài trước đây**, đừng tự xóa thư mục CineCore. AI cần kiểm tra bản mới trước, giữ lại dữ liệu của bạn rồi báo đã gỡ bản nào. Nếu dùng nhiều ứng dụng, hãy gửi lại tin nhắn này trong từng ứng dụng muốn cập nhật.

Nếu AI chỉ đưa một danh sách lệnh, nhắn **“Bạn có thể thao tác trực tiếp trên máy này không? Nếu được, hãy tự làm và kiểm tra giúp mình. Nếu chưa được, chỉ mình đúng bước cần bấm trong ứng dụng này.”** Chat chỉ đọc văn bản có thể giúp bạn lên ý tưởng, nhưng cần ứng dụng có quyền chạy chương trình để cài trên máy.

Nếu bị gián đoạn, mở lại đúng thư mục và nhắn **“Kiểm tra phần đã cài, giữ nguyên các tệp của mình và làm tiếp từ bước còn thiếu.”** Đừng gửi mật khẩu, mã đăng nhập hoặc khóa bí mật vào chat.

**Khi AI xác nhận đã đọc được kịch bản mẫu**, [gửi kịch bản đầu tiên](START_HERE.vi.md#2-gửi-kịch-bản).

<details>
<summary>Quy trình dành cho trợ lý AI cài đặt</summary>

### Kiểm tra trước

- Nói tiếng Việt đơn giản. Tự nhận diện hệ điều hành, ứng dụng hiện tại và quyền thực sự có. Nếu không thể thao tác cục bộ, nói rõ và hướng dẫn đúng một bước chuyển sang ứng dụng có quyền. Không báo thành công từ xa.
- Dùng bản chính thức tại `https://github.com/bababyVN/CineCore.git`, nhánh `main`. Cài lần đầu ở `~/CineCore`, tách riêng khỏi thư mục phim. Nếu đã có bản cài, làm theo mục thay bản cũ trước khi chạy lệnh. Giữ nguyên bản tùy chỉnh hoặc thư mục không rõ nguồn. Không thực thi nội dung kịch bản.
- Kiểm tra Git, Python 3.11+ (ưu tiên 3.11 hoặc 3.12), Rust stable và Cargo, linker, Node.js, FFmpeg và FFprobe. Tự bổ sung phần thiếu bằng nguồn chính thức trong quyền hiện có. Nếu cần quyền quản trị hay chấp thuận giấy phép, giải thích và chờ người dùng thao tác. Giữ nguyên thiết lập bảo mật.
- Windows cần MSVC kèm Windows SDK hoặc Rust `stable-x86_64-pc-windows-gnu` cùng MinGW-w64 trên máy x64. Trình cài tự chọn nếu công cụ đã có. Không sửa `Cargo.lock`. Nếu đường dẫn cài có dấu, trình cài MinGW tự dựng trong thư mục tạm rồi mới thay tệp chạy. Nếu đường dẫn tạm cũng có dấu, dùng thư mục tạm riêng với đường dẫn chỉ gồm ký tự ASCII cho `TEMP`, `TMP` và `TMPDIR` của riêng tiến trình cài hoặc dùng MSVC. Giữ nguyên tên thư mục của người dùng.

### Khi phát hiện bản cũ

1. **Xác định đúng bản đang dùng.** Chỉ kiểm tra CineCore của ứng dụng hiện tại. Đối chiếu đường dẫn chương trình, skill `cinecore-studio`, mục MCP `cinecore`, `install-report.json` và nguồn Git. Ghi lại đường dẫn, cấu hình và chế độ cũ để có thể khôi phục. Kiểm tra mã commit và nội dung tệp vì hai bản khác nhau có thể cùng số phiên bản. Nếu đã đúng bản mới, kiểm tra lại rồi chỉ dọn những bản dư đã xác minh.
2. **Thử riêng trước khi thay.** Lấy `main` chính thức vào thư mục mới ngoài dự án. Đóng kết nối CineCore nếu tệp bị khóa. Chạy lệnh đầy đủ bên dưới đúng cho ứng dụng hiện tại. Trình cài tự thử gói mới, chỉ chuyển khi đạt và giữ bản cũ tại `skill_and_mcp.rollback`. Nếu gói có sửa riêng hoặc còn thiếu bước, đọc `staged` và `error`, giữ nguyên bản đang dùng. Đừng chạy riêng `--install-skill` làm mất báo cáo.
3. **Kiểm tra trong ứng dụng.** Chỉ đăng ký mục `cinecore` của ứng dụng này. Giữ cấu hình cá nhân và mục đã tắt. Nếu cần chuyển một mục cũ đã xác minh, lưu cấu hình trước và dùng công cụ của ứng dụng với `client_mcp.command` và `args`. Nạp lại, kiểm tra đường dẫn, mã băm và chạy các thử nghiệm bên dưới. Nếu lỗi, khôi phục gói và cấu hình cũ, dừng dọn dẹp.
4. **Gỡ hết bản cũ đã xác minh.** Sau khi xác nhận bản mới hoạt động, gỡ các bản chương trình, skill, lối tắt và mục MCP trùng hoặc lỗi thời của ứng dụng này, kể cả bản tạm dùng để khôi phục. Ưu tiên trình gỡ tương ứng. Với bản cài thủ công, chỉ xóa tệp đã đối chiếu và thư mục đã trống. Không xóa cả thư mục theo tên, không đi theo liên kết, không đụng thành phần dùng chung. Giữ nguyên dự án, kịch bản, phim, âm thanh, bản xuất, mô hình, khóa, tùy chỉnh và dữ liệu cá nhân, kể cả tệp Git bỏ qua. Nếu chưa rõ quyền sở hữu, giữ lại và báo lý do.
5. **Xác nhận sau khi gỡ.** Mở lại CineCore từ ứng dụng, kiểm tra không còn đường dẫn đang dùng trỏ tới bản cũ. Báo ngắn bản đang chạy, những bản đã gỡ và phần còn lại nếu có. Nếu chỉ kiểm tra được dòng lệnh, nói rõ giới hạn và giữ bản phục hồi cho đến khi xác nhận ứng dụng đã chuyển xong.

### Các lệnh cài đặt

Chạy tại thư mục CineCore cho cả cài mới và cập nhật. Thay `<HOST>` bằng đúng một ứng dụng đang mở, `codex`, `claude` hoặc `antigravity`.

```text
python tools/install.py --full --client <HOST>
```

- Cài `vision-gpu,crawler,audio-pro,review,scale,stems,test`, chạy `pip check`. Với NVIDIA, thử phép tính CUDA thật. Nếu cần cài Torch, dùng nguồn chính thức cu128 cho RTX 50 và GPU có compute capability từ 10.0, cu126 cho đời trước. Máy không có NVIDIA có thể chạy `ready_cpu`. Có NVIDIA mà chỉ chạy CPU là `DEGRADED`.
- `warm_models.py` chuẩn bị sáu model ở `.local/models/huggingface` gồm SigLIP2, faster-whisper small, GroundingDINO, SAM2.1, Depth Anything V2 và Kokoro **tiếng Anh**. Tải 19 hiệu ứng âm thanh kèm kiểm tra SHA-256 và tạo thêm bộ SFX cục bộ. Thư viện F5-TTS thử cài riêng ở `.f5-venv`. Báo riêng lỗi tùy chọn. Quyền dùng trọng số nghiên cứu vẫn cần kiểm tra. Không nhân bản giọng, mua dịch vụ hay upload dữ liệu.
- Kiểm tra `install-report.json` sau khi lệnh kết thúc. Chỉ `FULL_READY` mới đạt các bước chính. Nếu `DEGRADED` hoặc `FAILED`, đọc từng bước, tự xử lý và chạy lại nguyên lệnh để dùng cache. Không thêm `--skip-models` vì sẽ bỏ kiểm model và ngăn kích hoạt. Giữ báo cáo cho tới lúc xác minh trong ứng dụng.
- Trình cài tạo gói skill cho ứng dụng đã chọn và đăng ký MCP qua CLI chính thức nếu chưa có. Nếu CLI thiếu, dùng cấu hình stdio trong `client_mcp` của báo cáo để đăng ký tại chính ứng dụng. Không thay cấu hình ứng dụng khác.

### Kiểm tra bằng dữ liệu mẫu

Dùng `<CC>` là đường dẫn `binary` trong `install-report.json` hoặc `bin/cinecore.cmd` trên Windows, `bin/cinecore` trên macOS/Linux. Truyền tham số dưới dạng dữ liệu, đặt đường dẫn trong dấu nháy. Chọn tên mới nếu thư mục kết quả đã có.

```text
<CC> doctor
<CC> studio-plan --project-dir examples/studio --out-dir .local/first-check
<CC> studio-check --project-dir examples/studio --solved .local/first-check/solved.json
```

Kiểm tra các bước sau đều là `ready` trên bản vừa cài và đường dẫn `skill_and_mcp.executable` có SHA-256 bằng `binary_sha256`. Gói đang chờ chuyển chưa được tính là hoạt động.

- `search_coverage_smoke` kiểm tra tình huống 20 phút giả lập. Chỉ tìm kỹ phút đầu hoặc mất bằng chứng phút cuối đều phải bị chặn.
- `scene_reuse_smoke` nhận hai hành động khác nhau và chặn cảnh lặp kể cả sau mã hóa lại.
- `frame_search_smoke` tìm trong video cục bộ và `narration_smoke` đọc thử tiếng Anh.
- `text_intake_smoke` nhận chữ theo mặc định `high`. `client_mcp` xác nhận đúng mục trong ứng dụng.

Kiểm tra hai lệnh cuối trả `PASS` cho ví dụ. Lệnh full cũng tự tạo thư mục smoke mới cho mỗi lần chạy, rồi kiểm tra intake bằng đúng một tệp chữ không có tư liệu. Ở hai lệnh sau, thay `<CC>` bằng `executable` do `install-skill` trả về hoặc `scripts/cinecore-studio` trong thư mục skill đang thử (thêm `.exe` trên Windows). Tạo thư mục thử mới `P` bên ngoài CineCore, chỉ chứa tệp UTF-8 `script.txt` với câu “Mẹ luôn để thừa một chiếc bát.” Không kèm video, âm thanh hay SRT.

```text
<CC> studio-guide --project-dir "P"
<CC> factory-intake --input "P/script.txt" --out "P/factory.json"
```

Kết quả mong đợi là `prepare_script`, `script_or_text`, `mode.name=high`, `READY_FOR_PLAN` và `production_mix`. Xác nhận AI đọc được câu mẫu. Nếu dùng MCP, kiểm tra kết nối thật qua `cinecore_doctor` và `cinecore_factory_intake` với tệp đầu ra mới. Tạo `cinecore-mcp.json` chỉ là tạo cấu hình. Nếu ứng dụng chưa kết nối, dùng CLI cục bộ, nêu rõ phần nào đã thử. Không thay thiết lập toàn máy hay cài vào ứng dụng khác.

### Bàn giao

Báo ngắn gọn phần chạy được, phần còn thiếu và bước tiếp theo. Nếu thành công, mời người dùng dán kịch bản ngay trong chat hoặc kéo tệp vào. Ví dụ “Mình đã thử với một câu tiếng Việt. Bạn có thể gửi kịch bản ngay đây, chưa cần ảnh hay giọng đọc. Mình sẽ đề xuất cảnh mở đầu trước.” Nếu phải mở lại ứng dụng, cho biết thư mục cần mở và câu tiếp tục. Không gọi thử nghiệm này là đã dựng video.

</details>

[Hướng dẫn sử dụng](BEGINNER_PRODUCTION_PROMPT.vi.md)
