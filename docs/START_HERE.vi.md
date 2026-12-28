# Bắt đầu với CineCore

Tài liệu này dành cho người không rành công nghệ. Bạn không cần biết dựng phim,
không cần có kho cảnh quay và không cần biết tên lệnh.

## Bạn chỉ cần gửi gì

Bạn có thể bắt đầu bằng một trong các cách sau:

- một ý tưởng viết bằng vài câu
- một file kịch bản `.txt`, `.md` hoặc `.srt`
- một file thu giọng `.wav` hoặc `.mp3`
- một thư mục đã có phim, ảnh, nhạc hoặc SFX

Chỉ có kịch bản vẫn chạy được. Agent sẽ đọc kịch bản, giúp chốt ý đồ, lập danh sách
cảnh cần tìm và đề nghị tìm nguồn công khai nếu bạn cho phép. Nếu chưa có giọng, agent
sẽ nói rõ hai lựa chọn là bạn gửi bản thu hoặc dùng một giọng local đã được cho phép.
Nó không giả vờ rằng một URL hay tiêu đề đã là cảnh quay được duyệt.

## Cài trên máy khách lần đầu

### Cách dễ nhất

1. Cài Python 3.11+, Rust/Cargo, Node.js và FFmpeg bằng trình cài chính thức của hệ
   điều hành.
2. Mở Claude, ChatGPT/Codex hoặc Antigravity có quyền chạy lệnh local.
3. Dán prompt trong [`BEGINNER_INSTALL_PROMPT.vi.md`](BEGINNER_INSTALL_PROMPT.vi.md).
4. Khi agent hỏi nơi cài, chấp nhận thư mục mặc định. Với model nghiên cứu hoặc Ollama,
   chọn Không ở lần đầu.
5. Chờ agent báo `doctor`, `studio-plan` và `studio-check` đã chạy xong. Bảo agent cài
   skill cho đúng host bạn đang dùng. Nếu agent yêu cầu mở phiên mới, hãy mở lại chat.

Prompt cài đặt không tải kịch bản, video, cookie hoặc API key lên cloud. Nó tạo venv
riêng, build binary, cấu hình MCP Studio và ghi `install-report.json` không có secret.

### Lệnh tối thiểu nếu bạn tự làm

```bash
git clone https://github.com/bababyVN/CineCore.git
cd CineCore
python tools/install.py --python-venv
python tools/install.py --install-base
python tools/install.py --build
```

Trên Windows, wrapper sau khi build là `bin\\cinecore.cmd`. Trên macOS/Linux là
`bin/cinecore`. Nếu máy thiếu linker Rust, hãy để agent đọc lỗi và chọn toolchain phù
hợp. Đừng sửa `Cargo.lock` bằng tay.

## Cách nói chuyện với agent khi bạn chỉ có kịch bản

Bạn có thể dán nguyên văn đoạn sau vào chat:

```text
Tôi chưa rành công nghệ. Hãy dùng CineCore để biến kịch bản tôi gửi thành một kế hoạch
video điện ảnh. Tôi chưa có footage, nhạc hay SFX.

Hãy nói chuyện với tôi bằng tiếng Việt, giải thích lựa chọn bằng câu ngắn và chỉ hỏi tối
đa ba câu dễ trả lời. Nếu tôi không biết chọn, dùng Medium, 16:9, 1080p, xử lý local,
không dùng dịch vụ trả phí. Trước tiên hãy:

1. đọc kịch bản như một biên tập viên, tóm tắt câu chuyện và đề xuất hook, turn, payoff;
2. chỉ ra đoạn nào cần người, hành động, địa điểm, âm thanh hoặc khoảng lặng;
3. hỏi tôi có cho phép tìm nguồn công khai trên Internet và tải các nguồn có quyền rõ
   ràng không;
4. nếu tôi đồng ý, tìm và ghi lại nguồn, quyền, thời điểm trim và lý do chọn cảnh;
5. nếu tôi chưa có giọng, đề xuất thu giọng của tôi hoặc một giọng local được phép dùng;
6. dựng workprint, nghe/xem lại, sửa điểm yếu có ROI cao rồi mới đề nghị bản tiếp theo.

Không tự thêm phụ đề. Chỉ thêm title, callout, lower-third hoặc một phrase khi nó có lý
do biên tập rõ ràng. Không dùng nhạc hoặc SFX để lấp khoảng trống. Nếu thiếu nguồn hoặc
quyền, nói rõ cảnh nào còn thiếu và dừng ở REVIEW thay vì bịa.
```

## Agent sẽ hỏi bạn những gì

Nó chỉ cần các câu trả lời đời thường, ví dụ:

- “Video này muốn người xem cảm thấy hoặc hiểu điều gì?”
- “Bạn cho phép tìm và tải nguồn công khai có quyền rõ ràng không?”
- “Bạn muốn dùng giọng của mình, giọng local được cấp phép hay chưa cần voice?”

Bạn có thể trả lời “bạn tự chọn”. Agent sẽ dùng Medium và ghi quyết định vào project.

## Ba tình huống thực tế

### Chỉ có kịch bản

Agent chạy `factory-intake` từ ý tưởng/kịch bản, tạo creative seed và source budget.
Sau khi được phép tìm nguồn, nó lập catalog, chọn candidate, kiểm tra trim thật và
giữ lại receipt. Bản đầu có thể ở `REVIEW` nếu thiếu voice, rights hoặc cảnh cần thiết.

### Có kịch bản và giọng đọc

Giọng đọc là voice clock. Agent căn câu, nhịp thở và khoảng lặng trước khi chọn cảnh,
nhạc hoặc SFX. Giọng không bị kéo dài để khớp một timeline tùy ý.

### Có thêm footage riêng

Agent kiểm tra đúng khung hình và âm thanh của từng file. Âm thanh trong footage chỉ là
`source_audio_candidate` cho đến khi được audition. Nó không tự giữ toàn bộ premix và
không tự đốt text transcript lên hình.

## Bạn nhận được gì

- một kế hoạch có thể kiểm tra
- danh sách nguồn và quyền sử dụng
- workprint để xem/nghe
- báo cáo lỗi và đề xuất sửa
- bản xuất chỉnh sửa được khi các cổng đều `PASS`

`REVIEW` nghĩa là cần người hoặc agent đa phương thức xem/nghe thêm. `BLOCK` nghĩa là
không nên xuất vì còn thiếu bằng chứng, quyền hoặc timing. Đây là cơ chế bảo vệ chất
lượng, không phải lỗi của người mới.

Xem thêm [prompt dựng cho người mới](BEGINNER_PRODUCTION_PROMPT.vi.md) và
[prompt cài đầy đủ](INSTALL_ALL_PROMPT.vi.md).
