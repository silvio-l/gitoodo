#!/usr/bin/env python3
"""The Gitoodo chime of the phone app (docs/mobile.md, "Notifications" and "Pairing").

A soft two-note chime (G5 then D6), 16-bit mono 44.1 kHz WAV, about 0.7 s, written to the path
given as the only argument. The checked-in sounds come from it:

    python3 scripts/mobile-chime.py /tmp/chime.wav
    cp /tmp/chime.wav src-mobile/gen/android/app/src/main/res/raw/gitoodo_chime.wav
    afconvert -f caff -d ima4 /tmp/chime.wav src-mobile/gen/apple/gitoodo-mobile_iOS/gitoodo_chime.caf
    afconvert -f m4af -d aac -b 64000 /tmp/chime.wav src/mobile/chime.m4a

Android plays the WAV for notifications (channel "questions"), iOS the CAF (iOS plays no sound
without a named file in the bundle), and the page plays the M4A after pairing. `afconvert` ships
with macOS. Standard library only.
"""

import math
import struct
import sys
import wave

RATE = 44100


def note(freq: float, start: int, length: float, amp: float) -> list[tuple[int, float]]:
    """One bell-like note: a quick attack, an exponential decay and two soft overtones."""
    out = []
    for i in range(int(length * RATE)):
        t = i / RATE
        attack = min(1.0, t / 0.006)
        env = attack * math.exp(-t * 7.0)
        wave_value = (
            math.sin(2 * math.pi * freq * t)
            + 0.28 * math.sin(2 * math.pi * 2 * freq * t)
            + 0.08 * math.sin(2 * math.pi * 3 * freq * t)
        ) / 1.36
        out.append((start + i, amp * env * wave_value))
    return out


def main(path: str) -> None:
    total = int(0.72 * RATE)
    buf = [0.0] * total
    for at, value in note(783.99, 0, 0.6, 0.55) + note(1174.66, int(0.11 * RATE), 0.6, 0.5):
        if at < total:
            buf[at] += value
    # A short fade, so the end never clicks.
    tail = int(0.03 * RATE)
    for i in range(tail):
        buf[total - tail + i] *= 1 - i / tail
    with wave.open(path, "wb") as out:
        out.setnchannels(1)
        out.setsampwidth(2)
        out.setframerate(RATE)
        out.writeframes(
            b"".join(struct.pack("<h", int(max(-1, min(1, x)) * 30000)) for x in buf)
        )


if __name__ == "__main__":
    if len(sys.argv) != 2:
        sys.exit("usage: mobile-chime.py <out.wav>")
    main(sys.argv[1])
