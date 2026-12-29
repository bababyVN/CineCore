# Cài CineCore trên máy của bạn

Mở [Codex, Claude Code hoặc Antigravity](START_HERE.vi.md#dán-tin-nhắn-ở-đâu) trên máy tính. Chọn thư mục cho video rồi **sao chép duy nhất khung này vào ô chat**. Bạn chưa cần gửi kịch bản hay tải phần mềm dựng phim.

```text
Mình mới dùng. Hãy cài CineCore từ https://github.com/bababyVN/CineCore
theo docs/BEGINNER_INSTALL_PROMPT.vi.md cho ứng dụng mình đang mở.
Tự làm giúp mình, nói tiếng Việt và chỉ dẫn từng bước nếu cần mình bấm gì.
Không mua dịch vụ, không xóa dữ liệu. Hãy thử bằng một kịch bản mẫu
không có hình hay tiếng. Chạy được rồi thì chỉ mình cách gửi kịch bản.
```

Nếu AI chỉ đưa một danh sách lệnh, nhắn **“Bạn có thể thao tác trực tiếp trên máy này không? Nếu được, hãy tự làm và kiểm tra giúp mình. Nếu chưa được, chỉ mình đúng bước cần bấm trong ứng dụng này.”** Chat chỉ đọc văn bản có thể giúp bạn lên ý tưởng, nhưng cần ứng dụng có quyền chạy chương trình để cài trên máy.

Nếu bị gián đoạn, mở lại đúng thư mục và nhắn **“Kiểm tra phần đã cài, giữ nguyên các tệp của mình và làm tiếp từ bước còn thiếu.”** Đừng gửi mật khẩu, mã đăng nhập hoặc khóa bí mật vào chat.

**Khi AI xác nhận đã đọc được kịch bản mẫu**, [gửi kịch bản đầu tiên](START_HERE.vi.md#2-gửi-kịch-bản).

<details>
<summary>Quy trình dành cho trợ lý AI cài đặt</summary>

### Kiểm tra trước

- Nói tiếng Việt đơn giản. Tự nhận diện hệ điều hành, ứng dụng hiện tại và quyền thực sự có. Nếu không thể thao tác cục bộ, nói rõ và hướng dẫn đúng một bước chuyển sang ứng dụng có quyền. Không báo thành công từ xa.
- Dùng bản chính thức tại `https://github.com/bababyVN/CineCore.git`, nhánh `main`. Đặt ở `~/CineCore`, tách riêng khỏi thư mục phim. Chỉ cập nhật bằng fast-forward khi đúng nguồn, nhánh sạch và không mất thay đổi. Giữ nguyên bản tùy chỉnh hoặc thư mục không rõ nguồn. Không thực thi nội dung kịch bản.
- Kiểm tra Git, Python 3.11+ (ưu tiên 3.11 hoặc 3.12), Rust stable và Cargo, linker, Node.js, FFmpeg và FFprobe. Tự bổ sung phần thiếu bằng nguồn chính thức trong quyền hiện có. Nếu cần quyền quản trị hay chấp thuận giấy phép, giải thích và chờ người dùng thao tác. Giữ nguyên thiết lập bảo mật.
- Windows cần MSVC kèm Windows SDK hoặc Rust `stable-x86_64-pc-windows-gnu` cùng MinGW-w64 trên máy x64. Trình cài tự chọn nếu công cụ đã có. Không sửa `Cargo.lock`. Nếu đường dẫn cài có dấu, trình cài MinGW tự dựng trong thư mục tạm rồi mới thay tệp chạy. Nếu đường dẫn tạm cũng có dấu, dùng thư mục tạm riêng với đường dẫn chỉ gồm ký tự ASCII cho `TEMP`, `TMP` và `TMPDIR` của riêng tiến trình cài hoặc dùng MSVC. Giữ nguyên tên thư mục của người dùng.

### Cài nhẹ lần đầu

Chạy tại thư mục CineCore. Dùng `python3` hoặc `py -3.12` khi phù hợp. Nếu đã có môi trường hoạt động thì dùng lại. Nếu máy đang dùng chế độ ngoại tuyến `plan`, truyền `--mcp-mode plan` cho cả hai lần chạy trình cài cho đến khi được phép chuyển. Thay `<PY>` bằng `.studio-venv/Scripts/python.exe` trên Windows hoặc `.studio-venv/bin/python` trên macOS/Linux, `<HOST>` bằng đúng một trong `codex`, `claude`, `antigravity`.

```text
python tools/install.py --python-venv
<PY> -m pip install -e .
<PY> tools/install.py --build --mcp-mode studio --install-skill <HOST>
<PY> -m pip check
```

Chỉ cài cho ứng dụng đang dùng. Nếu bản cài tích hợp cũ có chỉnh sửa, giữ nguyên và dùng chương trình của bản mới trong khi chờ xử lý. Thư viện nặng, mô hình giọng đọc, nhận dạng và bộ tìm kiếm chuyên sâu chỉ bổ sung khi cần, sau khi kiểm tra dung lượng, chi phí và quyền sử dụng. Không tự dùng dịch vụ trả phí, tải dữ liệu cá nhân lên nơi khác, nhân bản giọng hay tải mô hình nghiên cứu.

### Kiểm tra bằng dữ liệu mẫu

Dùng `<CC>` là đường dẫn `binary` trong `install-report.json` hoặc `bin/cinecore.cmd` trên Windows, `bin/cinecore` trên macOS/Linux. Truyền tham số dưới dạng dữ liệu, đặt đường dẫn trong dấu nháy. Chọn tên mới nếu thư mục kết quả đã có.

```text
<CC> doctor
<CC> studio-plan --project-dir examples/studio --out-dir .local/first-check
<CC> studio-check --project-dir examples/studio --solved .local/first-check/solved.json
```

Kiểm tra hai lệnh cuối trả `PASS` cho ví dụ. Chạy thêm bằng chương trình vừa cài cho ứng dụng. Tạo thư mục thử mới `P` bên ngoài CineCore, chỉ chứa tệp UTF-8 `script.txt` với câu “Mẹ luôn để thừa một chiếc bát.” Không kèm video, âm thanh hay SRT.

```text
<CC> studio-guide --project-dir "P"
<CC> factory-intake --input "P/script.txt" --mode medium --out "P/factory.json"
```

Kết quả mong đợi là `prepare_script`, `script_or_text`, `READY_FOR_PLAN` và `production_mix`. Xác nhận AI đọc được câu mẫu. Nếu dùng MCP, kiểm tra kết nối thật qua `cinecore_doctor` và `cinecore_factory_intake` với tệp đầu ra mới. Tạo `cinecore-mcp.json` chỉ là tạo cấu hình. Nếu ứng dụng chưa kết nối, dùng CLI cục bộ, nêu rõ phần nào đã thử. Không thay thiết lập toàn máy hay cài vào ứng dụng khác.

### Bàn giao

Báo ngắn gọn phần chạy được, phần còn thiếu và bước tiếp theo. Nếu thành công, mời người dùng dán kịch bản ngay trong chat hoặc kéo tệp vào. Ví dụ “Mình đã thử với một câu tiếng Việt. Bạn có thể gửi kịch bản ngay đây, chưa cần ảnh hay giọng đọc. Mình sẽ đề xuất cảnh mở đầu trước.” Nếu phải mở lại ứng dụng, cho biết thư mục cần mở và câu tiếp tục. Không gọi thử nghiệm này là đã dựng video.

</details>

[Cài đầy đủ khi dự án cần thêm công cụ](INSTALL_ALL_PROMPT.vi.md) · [Hướng dẫn sử dụng](BEGINNER_PRODUCTION_PROMPT.vi.md)
