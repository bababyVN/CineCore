# Lộ trình nâng CineCore sau NMB

Mục tiêu là tăng chất lượng cảm nhận được trên mỗi token và mỗi giờ máy. Không dùng số nguồn, số vòng gọi model hoặc điểm embedding làm mục tiêu thay cho chất lượng hình–lời–nhạc.

## Đã có sau bản NMB

- Dựng local từ nguồn đã duyệt, có SHA-256 và cổng PASS/CHECK/EXPORT.
- Tách High, Medium và Low thành chính sách có thể ghi vào `studio.json`.
- Medium ưu tiên cảm xúc sau khi đã khóa đúng nội dung.
- Bộ `workers/adaptive_routing.py` tìm beat khó để nâng lên High, đưa beat sạch xuống Low và giữ ca còn lại ở Medium thay vì chạy High cho cả video. Report ghi cả ước tính token và phần tiết kiệm theo kế hoạch.
- `workers/media_extractor.py` tạo một chỉ mục local chung cho video, audio và ảnh, có hash, stream facts và sidecar nhãn. CLI gọi bằng `cinecore media-index`. File không đổi được tái sử dụng.
- Có thêm XHigh và Max. XHigh dành cho flagship. Max là ngân sách hữu hạn cho beat critical có giá trị thông tin cao và luôn cần duyệt cuối.
- `cinecore studio-route` đã nối adaptive routing vào CLI. Nó đọc `report.json`, ghi queue mode và ước tính token. Nó không tự đổi cảnh hoặc tự duyệt nguồn.
- **Production sound loop** đã có sáu bus `voice`, `scene_dialogue`, `diegetic`, `music`, `sfx` và `room_tone`. `sound-reel-bridge` giữ candidate tiếng hiện trường theo đúng source clock. Candidate chỉ vào master sau `keep_source_audio=true` và được đo lại trong mix.
- **Quality loop** (`quality-loop` hoặc MCP `cinecore_quality_loop`) dựng master, chạy critic, đo speech headroom cùng các cửa sổ scene dialogue, sửa có giới hạn các chính sách ducking/foreground và lặp tối đa sáu vòng ở High. Nó ưu tiên bản PASS trước điểm proxy, ghi lịch sử và để unresolved assets ở `REVIEW`. Đây là vòng tự cải thiện thực thi được, không phải một điểm số trang trí.
- **Creative layer gate** (`creative-layers` hoặc MCP `cinecore_creative_layers`) khóa voice clock, word events, safe area, contrast và motion reason trước khi render picture. Nó nối agent intent với GFX worker, tránh để text effects trở thành một pass trang trí tách rời.
- **Combined review order** cho agent là `studio-reel` → `watch-critic` cho hình và nhịp → `quality-loop` cho production mix → `audio-audit` → `studio-check`. Hai critic giữ report riêng để một điểm số âm thanh tốt không che lỗi hình, và ngược lại.
- `watch-critic --apply` chỉ giữ patch khi preview sau patch không giảm điểm. Nếu giảm, nó phục hồi solved/blueprint/gfx plan và ghi audit rollback.

## Thứ tự đầu tư tiếp theo

### 1. Adaptive routing

Đây là việc có ROI cao nhất. Local scan, ASR, motion, shot card và confidence xử lý toàn bộ trước. Chỉ đưa lên model mạnh các beat có một trong các dấu hiệu sau:

- Hình đúng vật thể nhưng yếu cảm xúc
- Có suy luận nhân quả hoặc chuyển ý phức tạp
- Có diễn xuất, phản ứng hoặc khoảng lặng cần giữ nhịp
- Có confidence thấp hoặc hai ứng viên gần điểm nhau
- Có nguồn, quyền hoặc sự kiện cần agent duyệt

Ngưỡng ban đầu nâng tối đa 20% beat. Nếu video ổn định, giảm xuống 5–10%.

### 2. Emotional timing pass — đã đưa vào plan

Sau khi chọn cảnh, chạy một pass riêng chỉ trả lời ba câu hỏi.

1. Cảnh đã cho người xem đủ thời gian thấy diễn xuất chưa?
2. Điểm cắt có làm mất ánh mắt, phản ứng hoặc hậu quả không?
3. Hình có thể dẫn lời hoặc ở lại sau lời trong giới hạn nào?

Pass này không được đổi cảnh có action lock, số liệu, câu trích dẫn hoặc bằng chứng bắt buộc. Bản hiện tại đã áp dụng `post_pause_ms` khi word clock và khoảng im lặng cuối câu được đo rõ. Nó ghi lại từng beat, lý do và số mili giây trong `report.timing`. J-cut chỉ được dùng ở bước sau khi có cửa sổ âm thanh được duyệt, không suy đoán từ chữ.

### 3. Audio emotion pass

Giữ voice identity, vùng miền và phát âm trước. Sau đó đo prosody, khoảng thở và emphasis. Nhạc/SFX chỉ được thêm khi có event hoặc mood đã ghi trong brief. Dùng ducking theo từ khóa và điểm rơi cảm xúc, không dùng loudness cố định cho toàn video.

### 4. Critic loop có giới hạn

Chỉ chạy lại sau các beat bị đánh dấu. Không gửi lại toàn bộ transcript, vault hoặc contact sheet ở mỗi vòng. Mỗi patch phải có lý do, beat và trước/sau. Nếu không cải thiện confidence, emotion hoặc continuity thì bỏ patch.

### 5. Bộ đo chất lượng thật

Mỗi dự án nên lưu:

- Tỉ lệ beat PASS, REVIEW và BLOCK
- Tỉ lệ ứng viên có bằng chứng local
- Số beat được nâng High
- Số lần critic đổi cảnh hoặc chỉ đổi nhịp
- Số điểm audio–picture bị lệch
- Token uncached, cached và output riêng biệt
- Thời gian GPU, thời gian encode và dung lượng cache

Không dùng điểm trung bình duy nhất. Một beat sai sự kiện phải nặng hơn nhiều beat có điểm hình ảnh thấp.

## Cấu hình khuyến nghị

- Video chủ lực: Medium trước, adaptive High cho 5–20% beat khó
- Beat sạch, confidence cao có thể chạy Low theo `--low-fraction`, nhưng mọi beat có issue hoặc review vẫn bị giữ lại để xử lý.
- Video cần nghiên cứu sâu: High, nhưng cache brief và vault summary
- Sản xuất hàng loạt: Low, chỉ nâng beat confidence thấp
- Không gọi ba model frontier cho cùng một beat trừ khi đang làm benchmark

Ví dụ định tuyến sau khi có `report.json`:

```text
python workers/adaptive_routing.py report.json --high-fraction 0.15 --low-fraction 0.40 --out adaptive-routing.json
```

Hoặc dùng CLI sau khi chạy `studio-plan`:

```text
cinecore studio-route --report studio-plans/REVISION/report.json \
  --escalation-mode xhigh --out studio-plans/REVISION/adaptive-routing.json
```

`adaptive-routing.json` là hàng đợi cho agent. Nó không tự duyệt quyền và không tự đổi cảnh.
Có thể chọn `--escalation-mode xhigh` cho phim flagship. `--escalation-mode max`
chỉ đưa beat critical lên Max, còn beat khó thông thường lên XHigh. Nếu không
chọn, hệ thống dùng High để giữ chi phí ổn định.

## Cổng phát hành

Một bản xuất chỉ được coi là đạt khi local checks xác nhận clock, frame mapping, audio duration, provenance, rights và không còn beat bị chặn. `PASS` của metadata không tự chứng minh video là kiệt tác. Đánh giá cuối vẫn cần agent hoặc người dùng xem bản dựng.
