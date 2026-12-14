"""Generate reproducible music & 5.1 channel-isolation test signals (no third-party assets)."""
from pathlib import Path
import sys
import wave

import numpy as np


def audio_fixture(root):
    music = root / "music_vault" / "tribute"
    music.mkdir(parents=True, exist_ok=True)
    rate = 16000
    t = np.arange(20*rate)/rate
    for n in range(5):
        drop = 10+n
        level = np.where(t < 4, .12, np.where(t < drop-1, .31+.025*(t-4),
                                               np.where(t < drop, 0, np.where(t < 17, .85, .09))))
        audio = np.sin(t*2*np.pi*(120+n*30))*level*(.73+.25*np.exp(-25*(t % .5)))
        with wave.open(str(music / f"track-{n}.wav"), "wb") as wav:
            wav.setparams((1, 2, rate, 0, "NONE", "none"))
            wav.writeframes((audio*30000).astype("<i2").tobytes())
    return music.parent


if __name__ == "__main__":
    print(audio_fixture(Path(sys.argv[1])))
