# Hợp đồng phát hành bằng prompt cũ

Từ bản này trở đi, prompt trong [`BEGINNER_INSTALL_PROMPT.vi.md`](BEGINNER_INSTALL_PROMPT.vi.md) là đường vào duy nhất cho máy mới và máy đang nâng cấp. Mọi thay đổi làm tăng khả năng của CineCore phải được đưa vào luồng:

```text
python tools/install.py --full --client <HOST>
```

Không được yêu cầu người dùng đổi prompt, chọn branch, tự chạy một bộ lệnh phụ hoặc cài thêm một skill thủ công để nhận tính năng của bản stable.

## Điều kiện để gọi là stable

- `main` chứa mã, skill, MCP, worker, tài liệu và dependency của bản phát hành.
- `BEGINNER_INSTALL_PROMPT.vi.md` và bản tiếng Anh vẫn trỏ tới `main` và mô tả full install.
- `--full` cài extras, kiểm tra `pip`, CUDA hoặc CPU fallback, warm model local, build binary, MCP, skill, SFX và smoke test chữ.
- Skill đóng gói trong `skills/` và `.agent/` đồng bộ.
- Khi skill đang hoạt động có chỉnh sửa riêng, mỗi lần nâng cấp tạo một thư mục stage mới có revision riêng để lần cài sau không đụng stage cũ.
- Báo cáo `install-report.json` có revision, checksum binary và trạng thái `FULL_READY`, `DEGRADED` hoặc `FAILED`.
- Bất kỳ chốt nào thất bại đều làm installer dừng hoặc báo đúng trạng thái. Không coi bản cài thiếu thành công là stable.

## Kiểm tra trước khi push

Chạy tại thư mục checkout:

```text
python -m pytest -q tests/test_beginner_install_contract.py tests/test_install.py
python tools/install.py --full --client codex --skip-models --skip-f5
```

Sau khi kiểm tra, fast-forward cả `main` và `upgrade/edit-room` tới cùng commit. Chỉ khi hai nhánh đã cùng chứa thay đổi mới được nói rằng prompt cũ cài được bản mới.
