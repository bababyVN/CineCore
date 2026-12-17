# CineCore v0.9.0

CineCore là source engine local-first cho agent đạo diễn. Rust quyết định timeline, bằng chứng, quyền dùng và điểm cắt. Worker Python đọc metadata hình/âm thanh khi người vận hành cho phép. Lập kế hoạch Studio mặc định chỉ đọc JSON/TOML, không giải mã media, không tải mạng và không gọi mô hình.

CineCore không thể cam kết mọi video là kiệt tác tự động. Nó chặn cảnh thiếu bằng chứng, mốc thoại sai, bản nhạc chưa đo, quyền chưa rõ và trim đã đổi. Đánh giá nghệ thuật cuối cùng thuộc người dùng và agent.

## Cài đặt portable

Từ một checkout sạch, chạy python tools/install.py --python-venv, sau đó build bằng cargo build --locked --release --bin cinecore. Kiểm tra bằng target/release/cinecore doctor. Script chỉ tạo .studio-venv, bin/, cinecore-mcp.json và báo cáo hash. --install-base mới cài package Python. --build có thể gộp bước Rust. Không có model, media hay credential nào nằm trong Git. Dùng CINECORE_HOME nếu đặt checkout ở nơi khác.

MCP có chế độ plan và all. CINECORE_MCP_MODE=plan chỉ mở doctor, genre, Studio plan/check và catalog offline. all mới hiện lệnh legacy và production. Mặc định MCP loại khóa API đám mây khỏi tiến trình con.

## Quy trình Studio không media

Một project gồm blueprint.json, studio.json, vault.json hoặc vault/vault.json, cùng style.toml tùy chọn. Chạy studio-init, rồi studio-plan, rồi studio-check --solved. Lệnh plan tạo summary.json, queue.json, research.json, sound.json, credits.json và quyết định từng beat. PASS chỉ có nghĩa metadata đã thỏa hợp đồng. Không gọi studio-export cho tới khi người dùng duyệt quyền, hash tệp và cho phép bước production.

## Tìm nguồn có kiểm soát

workers/studio_research.py nhận query đã duyệt, lập catalog SQLite từ JSONL và xếp hạng theo câu, thực thể, nhà xuất bản, thời gian và loại nguồn. Provider công khai gồm Wikimedia Commons, Internet Archive, Openverse, Wikipedia, Crossref và Europe PMC. --online là opt-in và chỉ gửi từ khóa đã duyệt. Kết quả luôn unchecked, giữ URL, đoạn trích, publisher, provenance và rights unknown. Không có khái niệm quét một nghìn tỷ nguồn trong một lệnh. Quy mô thực tế là catalog phân trang, giới hạn yêu cầu và cache cục bộ.

## Voice và âm nhạc

F5-TTS vẫn là đường dẫn local thử nghiệm. OmniVoice là adapter tùy chọn, không fine-tune và không tải model. Dùng voice-omni --check với model directory, reference recording được phép và transcript chính xác. Identity, vùng miền và phát âm được kiểm tra trước cảm xúc. voice-omni không tự đánh giá giọng là kiệt tác.

Music map cần audiomap đã đo energy, phrase, downbeat, hard stop, LUFS và peak. CineCore chọn từng đoạn theo chapter/genre, mốc agent, câu thoại và khoảng lặng. SFX chỉ được gắn với onset đã quan sát và bị loại nếu đè lên từ hoặc khoảng bảo vệ.

## Mô hình, quyền và release

Mô hình local Ollama phải tồn tại sẵn, đúng capability và không phải alias remote. Backend cloud chỉ chạy khi người dùng đặt CINECORE_ALLOW_CLOUD_AI=1 và cung cấp model ID rõ ràng. API key không tự cấp consent.

studio-export là bước duy nhất có thể đọc duration, probe media, render graphics và tạo draft. Nó yêu cầu hash SHA-256 của từng nguồn được duyệt và chặn output nếu tệp thay đổi. Kết quả export được đánh dấu media_quality_verified=false cho tới khi người dùng và agent xem/nghe thật.

## Kiểm tra mã

Các lệnh an toàn là cargo check --workspace --locked --all-targets, cargo test --locked -p cinecore-studio -p cinecore-ir -p cinecore-solver -p cinecore-critic, python -m pytest -q tests/test_studio_metadata.py tests/studio_contract.py và node --check mcp/studio.mjs. Chúng chỉ kiểm tra mã, JSON, SQLite giả lập, MCP và metadata. Chúng không phải bằng chứng chất lượng hình/âm thanh studio.

Xem thêm docs/STUDIO.md, ARCHITECTURE.md, docs/CLI.md, hướng dẫn agent và LICENSE.
