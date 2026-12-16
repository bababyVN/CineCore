# F5-TTS Kaggle Free T4 (16 GB VRAM) LoRA Fine-Tune Guide

Mục tiêu: Train 1 giọng kể chuyện sạch (~30–60 phút dataset thu âm của bạn) miễn phí trên Kaggle `GPU T4 x2 / T4 (16 GB VRAM)` trong ~1 giờ, rồi kéo checkpoint nhẹ về chạy local 8 GB VRAM qua `cinecore voice-f5` ở `2–3 GB VRAM`.

## 1. Chuẩn bị Dataset sạch
- Độ dài tối thiểu: **15–45 phút** giọng đọc sạch (phòng kín, `-16 LUFS`, không nhạc nền, không reverb).
- Cắt từng câu `3–11 giây` (`24 kHz`, mono WAV) kèm `metadata.csv` định dạng `audio_file|text`.

## 2. Chạy Fine-Tune trên Kaggle Notebook (T4 16 GB VRAM)
```bash
pip install f5-tts datasets soundfile
# Chạy LoRA / fine-tune F5TTS_v1_Base trên dataset vừa upload:
f5-tts_finetune-cli \
  --exp_name F5TTS_v1_Base \
  --learning_rate 1e-5 \
  --batch_size_per_gpu 3200 \
  --max_samples 16 \
  --epochs 40 \
  --save_per_updates 1000 \
  --tokenizer char \
  --dataset_name my_narrator_vi_en
```

## 3. Đem Checkpoint về Máy Local (RTX 3070 8 GB VRAM)
1. Tải file checkpoint `.safetensors` + `vocab.txt` từ Output của Kaggle Notebook về `models/f5/`.
2. Chuẩn bị **4 file mẫu tham chiếu (`4-mood ref bank`)** từ chính giọng đọc đó:
   `refs/ref_bank.json`:
   ```json
   {
     "curious": { "audio": "refs/curious_8s.wav", "text": "exact transcript..." },
     "story":   { "audio": "refs/story_9s.wav",   "text": "exact transcript..." },
     "tense":   { "audio": "refs/tense_8s.wav",   "text": "exact transcript..." },
     "calm":    { "audio": "refs/calm_10s.wav",   "text": "exact transcript..." }
   }
   ```
3. Gọi `cinecore voice-f5` với đủ Humanize Chain + Best-of-N Whisper QC cho 60 giây Hook đầu (`WER -> 0%`):
   ```powershell
   .\target\release\cinecore.exe voice-f5 `
     --ref-audio refs\story_9s.wav --ref-text "..." `
     --ref-bank refs\ref_bank.json --humanize --hook-qc-n 3 `
     --script projects\demo\script.srt --out projects\demo\voice.wav
   ```
