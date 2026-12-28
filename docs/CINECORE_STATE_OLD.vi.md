# Sơ đồ trạng thái CineCore cũ

Đây là mô hình của luồng Studio trước khi thêm `reference-compare`. CineCore cũ đã có các cổng bằng chứng, quyền nguồn, âm thanh và export. Nó chưa có cổng trực tiếp để so candidate với một reference hình/tiếng rồi trả recommendation cho patch kế tiếp.

```mermaid
stateDiagram-v2
    [*] --> NeedInput
    NeedInput --> Intake: factory-intake
    Intake --> Prepare: idea/script/audio/film nhận diện
    Prepare --> Plan: studio-start / studio-plan
    Plan --> Research: query schedule + source budget
    Research --> Evidence: discover/acquire/index
    Evidence --> Review: inspect-clip + visual/audio observation
    Evidence --> Research: thiếu candidate hoặc rights
    Review --> Sound: sound-editorial + audio strategy
    Sound --> Render: production-mix / source-control audition
    Render --> Critic: studio-reel / draft-preview
    Critic --> Patch: watch-critic hoặc quality-loop phát hiện yếu
    Patch --> Render: áp dụng patch có giới hạn
    Critic --> Check: không còn lỗi đo được
    Check --> Review: REVIEW hoặc BLOCK
    Check --> Export: PASS + solved không đổi + provenance đủ
    Export --> [*]
    Research --> Blocked: hết nguồn hoặc quyền chưa rõ
    Evidence --> Blocked: trim không quan sát được
    Sound --> Blocked: thiếu layer bắt buộc
    Blocked --> Research: agent mở rộng mode hoặc tìm source khác
```

## Ý nghĩa trạng thái

| Trạng thái | CineCore cũ đang giữ gì | Điều kiện ra trạng thái |
|---|---|---|
| `NeedInput` | Chưa có một input đủ rõ | Có idea, script, audio, film hoặc folder local |
| `Intake` | Route, provenance và audio policy | `factory-intake` trả route hợp lệ |
| `Prepare` | Intent, genre, voice clock, mode | Brief và mốc lời hợp lệ |
| `Plan` | Beat map, source budget và query schedule | `studio-plan` tạo revision |
| `Research` | Metadata/candidate pool | Có request thật hoặc catalog local |
| `Evidence` | Source, rights, trim, hash | Candidate được acquire và có provenance |
| `Review` | Visual observation, speech risk, beat fit | Agent duyệt các trim cần dùng |
| `Sound` | Voice, scene dialogue, music, SFX, room tone, silence | `sound-editorial` và mix plan đầy đủ |
| `Render` | Workprint frame-locked | MP4 có đủ picture/audio duration |
| `Critic` | Score và revision triggers | Critic đọc render mới, không chấm metadata |
| `Patch` | Thay đổi được giới hạn | Patch có lý do, rerender và rollback được |
| `Check` | Release gates | Solved, SHA, rights, audio, footage và timing được kiểm lại |
| `Export` | Editable draft/final export | Chỉ mở khi `PASS` |
| `Blocked` | Gap phải hiện rõ | Chỉ thoát khi evidence, sound hoặc rights được giải quyết |

## Khoảng trống của mô hình cũ

`Critic → Patch` chỉ biết điểm nội bộ của candidate. Nó chưa biết candidate lệch reference ở nhịp, shot size, warmth, loudness hay LRA bao nhiêu. Vì vậy agent có thể sửa đúng một metric nội bộ nhưng vẫn đi xa khỏi mẫu. `reference-compare` được thêm giữa `Critic` và `Patch` để biến drift thành recommendation có thứ tự ưu tiên.
