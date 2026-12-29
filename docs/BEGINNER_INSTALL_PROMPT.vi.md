# Cài mới hoặc thay bản CineCore cũ

Mở [Codex, Claude Code hoặc Antigravity](START_HERE.vi.md#dán-tin-nhắn-ở-đâu) trên máy tính. Chọn thư mục cho video rồi **sao chép duy nhất khung này vào ô chat**. Bạn chưa cần gửi kịch bản hay tải phần mềm dựng phim.

```text
Cài CineCore mới nhất cho ứng dụng mình đang mở theo hướng dẫn tại
https://github.com/bababyVN/CineCore/blob/main/docs/BEGINNER_INSTALL_PROMPT.vi.md
Đây là máy mới. Hãy cài bản đầy đủ mạnh nhất bằng toàn bộ tính năng local miễn phí,
gồm GPU/CUDA nếu máy hỗ trợ, toàn bộ Python extras, model hiểu hình và nhận dạng giọng,
SFX, MCP và skill cho ứng dụng hiện tại. Đừng chọn bản lõi gọn nhẹ và đừng hỏi mình
có muốn cài thư viện nặng hay model hay không. Tự dò phần cứng, dung lượng và quyền.
Thử bằng một kịch bản mẫu chỉ có chữ. Khi ứng dụng chạy đúng bản mới,
hãy gỡ hết các bản CineCore cũ của ứng dụng này. Nếu lỗi, khôi phục bản cũ.
Giữ nguyên dự án, tư liệu và cài đặt riêng. Không dùng dịch vụ trả phí hay upload dữ liệu.
Tự làm giúp mình, hướng dẫn bằng tiếng Việt khi cần mình bấm gì.
Xong thì chỉ mình cách gửi kịch bản.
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
2. **Thử riêng trước khi thay.** Lấy `main` chính thức vào thư mục mới bên ngoài dự án. Chạy các lệnh cài bên dưới, bỏ `--install-skill <HOST>` trong lần dựng thử. Dùng chương trình mới chạy `<CC> install-skill --client <HOST> --skills-dir "<THU_MUC_THU>"` ở thư mục riêng cùng ổ, ngoài nơi ứng dụng tự nạp skill. Chạy kiểm tra ví dụ và kịch bản mẫu bên dưới. Không dùng dự án thật để thử.
3. **Chuyển sang bản mới.** Nếu cần, lưu công việc và đóng kết nối CineCore đang giữ tệp. Khi cả hai lần thử đạt, giữ bản sao có thể phục hồi của gói cũ ngoài thư mục nạp skill rồi đưa gói đã thử vào vị trí hoạt động. Chỉ thay tệp thuộc CineCore. Nếu gặp `Existing skill differs`, đối chiếu với bản phát hành cũ và giữ riêng mọi chỉnh sửa cá nhân. Chạy lại `<PY> tools/install.py --mcp-mode <MODE> --install-skill <HOST>` với chế độ đã chọn để ghi đúng đường dẫn vào báo cáo. Chỉ đổi đường dẫn chạy và mục MCP của CineCore trong ứng dụng này. Nạp lại, kiểm tra đúng đường dẫn và nội dung tệp mới rồi thử lại với đầu ra mới. Nếu lỗi, khôi phục gói và cấu hình cũ, dừng dọn dẹp.
4. **Gỡ hết bản cũ đã xác minh.** Sau khi xác nhận bản mới hoạt động, gỡ các bản chương trình, skill, lối tắt và mục MCP trùng hoặc lỗi thời của ứng dụng này, kể cả bản tạm dùng để khôi phục. Ưu tiên trình gỡ tương ứng. Với bản cài thủ công, chỉ xóa tệp đã đối chiếu và thư mục đã trống. Không xóa cả thư mục theo tên, không đi theo liên kết, không đụng thành phần dùng chung. Giữ nguyên dự án, kịch bản, phim, âm thanh, bản xuất, mô hình, khóa, tùy chỉnh và dữ liệu cá nhân, kể cả tệp Git bỏ qua. Nếu chưa rõ quyền sở hữu, giữ lại và báo lý do.
5. **Xác nhận sau khi gỡ.** Mở lại CineCore từ ứng dụng, kiểm tra không còn đường dẫn đang dùng trỏ tới bản cũ. Báo ngắn bản đang chạy, những bản đã gỡ và phần còn lại nếu có. Nếu chỉ kiểm tra được dòng lệnh, nói rõ giới hạn và giữ bản phục hồi cho đến khi xác nhận ứng dụng đã chuyển xong.

### Các lệnh cài đặt

Chạy tại thư mục CineCore. Đây là cài đặt **full local**, không dùng luồng lõi gọn nhẹ. Dùng `python3` hoặc `py -3.12` khi phù hợp. Dùng môi trường riêng của bản mới. Nếu máy đang dùng chế độ ngoại tuyến `plan`, truyền `--mcp-mode plan` cho cả hai lần chạy trình cài cho đến khi được phép chuyển. Thay `<PY>` bằng `.studio-venv/Scripts/python.exe` trên Windows hoặc `.studio-venv/bin/python` trên macOS/Linux, `<HOST>` bằng đúng một trong `codex`, `claude`, `antigravity`.

```text
python tools/install.py --python-venv
<PY> -m pip install --upgrade pip setuptools wheel
<PY> -m pip install -e ".[vision-gpu,crawler,audio-pro,review,scale,stems,test]"
<PY> tools/warm_models.py --root . --model-cache .local/models/huggingface --out .local/model-warmup-report.json
<PY> -m venv .f5-venv
<F5PY> -m pip install -r requirements-f5.txt
Windows thay `<F5PY>` bằng `.f5-venv\Scripts\python.exe`, macOS/Linux bằng `.f5-venv/bin/python`. Nếu wheel F5-TTS không tương thích, ghi `unavailable` vào report và tiếp tục, không giả vờ đã cài.
<PY> tools/install.py --build --mcp-mode studio --install-skill <HOST>
<PY> -m pip check
```

Đây là luồng cài đầy đủ. Sau khi cài extras, chạy các bước warm-up trong `INSTALL_ALL_PROMPT.vi.md` cho SigLIP2, faster-whisper small, GroundingDINO, SAM2.1 và Depth Anything V2 trong `CineCore/.local/models/huggingface`. Tự chọn CUDA nếu `torch.cuda.is_available()` đúng, nếu không thì dùng CPU fallback và ghi rõ. Cài package của F5-TTS, InsightFace và Ollama khi nguồn chính thức khả dụng. Nếu thiếu chương trình Ollama, tự cài từ nguồn chính thức của hệ điều hành rồi chạy lại `doctor`; nếu đủ RAM/VRAM và dung lượng, tải một model local phù hợp như `qwen3:8b` hoặc `qwen3:4b`. Ghi rõ model và license. Không tự bật weights research bị giới hạn giấy phép hoặc dịch vụ nền. Ghi `ready`, `fallback_cpu`, `blocked_license` hoặc `unavailable` cho từng thành phần vào `install-report.json`. Không dùng dịch vụ trả phí, không upload dữ liệu riêng, không nhân bản giọng và không coi model đã tải là đã được phép dùng thương mại.

### Kiểm tra bằng dữ liệu mẫu

Dùng `<CC>` là đường dẫn `binary` trong `install-report.json` hoặc `bin/cinecore.cmd` trên Windows, `bin/cinecore` trên macOS/Linux. Truyền tham số dưới dạng dữ liệu, đặt đường dẫn trong dấu nháy. Chọn tên mới nếu thư mục kết quả đã có.

```text
<CC> doctor
<CC> studio-plan --project-dir examples/studio --out-dir .local/first-check
<CC> studio-check --project-dir examples/studio --solved .local/first-check/solved.json
```

Kiểm tra hai lệnh cuối trả `PASS` cho ví dụ. Ở hai lệnh sau, thay `<CC>` bằng `executable` do `install-skill` trả về hoặc `scripts/cinecore-studio` trong thư mục skill đang thử (thêm `.exe` trên Windows). Tạo thư mục thử mới `P` bên ngoài CineCore, chỉ chứa tệp UTF-8 `script.txt` với câu “Mẹ luôn để thừa một chiếc bát.” Không kèm video, âm thanh hay SRT.

```text
<CC> studio-guide --project-dir "P"
<CC> factory-intake --input "P/script.txt" --mode medium --out "P/factory.json"
```

Kết quả mong đợi là `prepare_script`, `script_or_text`, `READY_FOR_PLAN` và `production_mix`. Xác nhận AI đọc được câu mẫu. Nếu dùng MCP, kiểm tra kết nối thật qua `cinecore_doctor` và `cinecore_factory_intake` với tệp đầu ra mới. Tạo `cinecore-mcp.json` chỉ là tạo cấu hình. Nếu ứng dụng chưa kết nối, dùng CLI cục bộ, nêu rõ phần nào đã thử. Không thay thiết lập toàn máy hay cài vào ứng dụng khác.

### Bàn giao

Báo ngắn gọn phần chạy được, phần còn thiếu và bước tiếp theo. Nếu thành công, mời người dùng dán kịch bản ngay trong chat hoặc kéo tệp vào. Ví dụ “Mình đã thử với một câu tiếng Việt. Bạn có thể gửi kịch bản ngay đây, chưa cần ảnh hay giọng đọc. Mình sẽ đề xuất cảnh mở đầu trước.” Nếu phải mở lại ứng dụng, cho biết thư mục cần mở và câu tiếp tục. Không gọi thử nghiệm này là đã dựng video.

</details>

[Cài đầy đủ khi dự án cần thêm công cụ](INSTALL_ALL_PROMPT.vi.md) · [Hướng dẫn sử dụng](BEGINNER_PRODUCTION_PROMPT.vi.md)
