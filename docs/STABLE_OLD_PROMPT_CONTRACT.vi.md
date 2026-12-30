# Hợp đồng phát hành bằng prompt cũ

Từ bản này trở đi, prompt trong [`BEGINNER_INSTALL_PROMPT.vi.md`](BEGINNER_INSTALL_PROMPT.vi.md) là đường vào duy nhất cho máy mới và máy đang nâng cấp. Mọi thay đổi làm tăng khả năng của CineCore đều đi qua cùng một lệnh.

```text
python tools/install.py --full --client <HOST>
```

Không được yêu cầu người dùng đổi prompt, chọn branch, tự chạy một bộ lệnh phụ hoặc cài thêm một skill thủ công để nhận tính năng của bản stable.

## Điều kiện để gọi là stable

- `main` chứa mã, skill, MCP, worker, tài liệu và dependency của bản phát hành.
- `BEGINNER_INSTALL_PROMPT.vi.md` và bản tiếng Anh vẫn trỏ tới `main` và mô tả full install.
- `--full` cài extras, kiểm tra `pip`, CUDA hoặc CPU fallback, warm model local, build binary, MCP, skill, SFX và smoke test chữ.
- Skill đóng gói trong `skills/` và `.agent/` đồng bộ.
- Bắt buộc `scene_reuse_smoke=ready` trên tệp thực thi đóng gói có SHA-256 trùng bản build. Bài thử dựng hai hành động khác nhau, chặn mã cảnh trùng và bản phát lại đã mã hóa lại. Nếu mới kiểm bản chờ chuyển, trạng thái vẫn là `DEGRADED`.
- Bắt buộc kiểm tra mặc định High trong `text_intake_smoke`, tìm tiếp theo phút ở `search_coverage_smoke`, so khung bằng `frame_search_smoke`, đọc tiếng Anh qua `narration_smoke` và kết nối đúng ứng dụng ở `client_mcp`. Cần đủ sáu model và 19 SFX đã xác minh.
- Khi skill đang hoạt động có chỉnh sửa riêng, mỗi lần nâng cấp tạo một thư mục stage mới có revision riêng để lần cài sau không đụng stage cũ.
- Báo cáo `install-report.json` có revision, checksum binary và trạng thái `FULL_READY`, `DEGRADED` hoặc `FAILED`.
- Bất kỳ chốt nào thất bại đều làm installer dừng hoặc báo đúng trạng thái. Không coi bản cài thiếu thành công là stable.

## Kiểm tra trước khi push

Chạy trong một bản Git sạch với hồ sơ ứng dụng riêng. Chạy lệnh đầy đủ lần hai để thử cập nhật, kiểm tra SHA-256 và các mục MCP đã có. Lượt bỏ qua model phải trả `DEGRADED`, giữ nguyên gói đang dùng.

```text
python -m pytest -q tests/test_beginner_install_contract.py tests/test_install.py
python tools/install.py --full --client codex
python tools/install.py --full --client codex --skip-models --skip-f5
```

Sau khi kiểm tra, fast-forward cả `main` và `upgrade/edit-room` tới cùng commit. Chỉ khi hai nhánh đã cùng chứa thay đổi mới được nói rằng prompt cũ cài được bản mới.
