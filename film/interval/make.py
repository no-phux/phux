"""Render the eighteen-second study into a dedicated output directory."""
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
import subprocess
import sys
import wave

import imageio_ffmpeg
import numpy as np
from PIL import Image


def sound(path):
    rate = 48000
    t = np.arange(rate * 18) / rate
    rng = np.random.default_rng(806)
    mix = np.zeros((len(t), 2))
    # A contact transducer against the underside of a key. The two halves
    # of its travel are separated by the entire length of the shot.
    for onset, pan in [(0.42, 0), (12.88, -0.85), (13.72, 0.85), (17.2, 0)]:
        u = np.maximum(0, t - onset)
        pressure = np.sin(2*np.pi*(39*u - 3*np.exp(-64*u))) * np.exp(-4*u)
        click = rng.normal(size=len(t))*np.exp(-240*u)*np.minimum(1, 800*u)
        mix += (pressure + 0.46*click)[:, None] * [1-pan*.5, 1+pan*.5]

    # Independent microscopic impacts gather into a single receding roar.
    for start in rng.uniform(.6, 12, 4200):
        pos = int(start*rate)
        u = t[:2400]
        pitch = rng.uniform(520, 6400) * np.exp(-.18*start)
        tick = np.sin(2*np.pi*pitch*u) * np.exp(-u*rng.uniform(90, 420))*np.minimum(1, u*900)
        pan = np.sin(start*1.3 + rng.normal())
        level = .014 + .066*np.exp(-((start-8)/2.1)**2)
        mix[pos:pos+len(u)] += tick[:, None]*level*[1-pan, 1+pan]
    for channel in range(2):
        wind = np.interp(t, t[::160], rng.normal(size=len(t[::160])))
        mix[:, channel] += .16*wind*np.exp(-((t-9)/2.6)**2)
    # Roll off subsonic drift and round the attack of the metal contacts.
    hz = np.fft.rfftfreq(len(t), 1/rate)
    response = (1-np.exp(-(hz/20)**4))*np.exp(-(hz/7000)**4)
    mix = np.fft.irfft(np.fft.rfft(mix, axis=0)*response[:, None], axis=0)
    mix *= np.clip(np.minimum(t, 18-t), 0, 1)[:, None]
    room = rng.normal(0, .008, mix.shape)
    mix += room*np.clip(np.minimum(t, 18-t)*12, 0, 1)[:, None]
    with wave.open(str(path), "wb") as out:
        out.setparams((2, 2, rate, 0, "NONE", ""))
        out.writeframes((np.tanh(mix)*24600).astype("<i2").tobytes())


def main(root):
    frames = root / "frames"
    frames.mkdir(parents=True, exist_ok=True)
    renderer = root / "ridges"
    subprocess.run(["g++", "-std=c++17", "-O3", Path(__file__).with_name("ridges.cpp"),
                    "-o", renderer], check=True)

    def frame(index):
        rgb = subprocess.check_output([renderer, str(index)])
        return Image.frombytes("RGB", (1920, 804), rgb)

    with ThreadPoolExecutor(8) as pool:
        sheet = Image.new("RGB", (1440, 1208))
        for i, image in enumerate(pool.map(frame, [24, 96, 144, 192, 240, 288, 336, 384])):
            sheet.paste(image.resize((720, 302)), (720*(i%2), 302*(i//2)))
        sheet.save(root / "frames.jpg", quality=95)
        if "--proof" in sys.argv:
            return

        def save(index):
            frame(index).save(frames / f"{index:04}.png", compress_level=1)

        list(pool.map(save, range(432)))
    sound(root / "contact.wav")
    subprocess.run([imageio_ffmpeg.get_ffmpeg_exe(), "-loglevel", "error", "-y",
                    "-framerate", "24", "-i", frames / "%04d.png", "-i", root / "contact.wav",
                    "-c:v", "libx264", "-crf", "15", "-pix_fmt", "yuv420p", "-movflags",
                    "+faststart", "-c:a", "aac", "-b:a", "256k", root / "interval.mp4"], check=True)
    subprocess.run(["bloodshot", "qa", "--frames", frames, "--fps", "24",
                    "--audio", root / "contact.wav"], check=True)


if __name__ == "__main__":
    main(Path(sys.argv[1]).resolve())
