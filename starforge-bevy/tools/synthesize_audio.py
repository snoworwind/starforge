"""Build the STARFORGE game sound bank. Python 3.10+, NumPy; no sample inputs.

    python tools/synthesize_audio.py            # replace the generated WAVs
    python tools/synthesize_audio.py --check    # compare PCM and check levels/seams

One-shots are mono so the game can position them in 3D. The three continuous
beds are stereo, with an integer number of periods in every modulation and
oscillator. FFT-shaped noise and wrapped impulses share the same period.
"""
import argparse
import io
from pathlib import Path
import wave
from zlib import crc32

import numpy as np


RATE = 32_000
TAU = 2 * np.pi
AUDIO = Path(__file__).resolve().parents[1] / "assets" / "audio"


def clock(duration):
    return np.arange(round(RATE * duration)) / RATE


def rms(x):
    return np.sqrt(np.mean(x * x))


def colour(x, low, high):
    """Circular filter. Steep skirts keep shifted playback clear of hiss."""
    f = np.fft.rfftfreq(len(x), 1 / RATE)
    response = (1 - np.exp(-(f / low) ** 4)) * np.exp(-(f / high) ** 4)
    return np.fft.irfft(np.fft.rfft(x) * response, n=len(x))


def noise(rng, n, low, high):
    samples = colour(rng.standard_normal(n), low, high)
    return samples / rms(samples)


def ramp(t, duration):
    return np.sin(np.clip(t / duration, 0, 1) * TAU / 4) ** 2


def glide(t, start, end, time):
    """Integral of pitch settling exponentially towards the final note."""
    return TAU * (end * t + (start - end) * time * (1 - np.exp(-t / time)))


class Cue:
    def __init__(self, name, seconds):
        self.name = name
        self.t = clock(seconds)
        self.sound = np.zeros_like(self.t)
        # Editing one cue never perturbs any other cue's noise or grains.
        self.rng = np.random.default_rng(crc32(name.encode("ascii")))

    def layer(self, at, source):
        start = round(at * RATE)
        dest = self.sound[start:start + len(source)]
        dest += source[:len(dest)]

    def tone(self, at, gain, hz, decay, *, start=None, bend=.016, attack=.002,
             fm=0., ratio=2.16):
        t = self.t[:round((attack + 10 * decay) * RATE)]
        phase = glide(t, start or hz, hz, bend)
        index = fm * np.exp(-t / (.47 * decay))
        wave = np.sin(phase + index * np.sin(phase * ratio))
        self.layer(at, gain * wave * ramp(t, attack) * np.exp(-t / decay))

    def brush(self, at, gain, low, high, decay, attack=.002):
        t = self.t[:round((attack + 9 * decay) * RATE)]
        wave = noise(self.rng, len(t), low, high)
        self.layer(at, gain * wave * ramp(t, attack) * np.exp(-t / decay))

    def strike(self, at, gain, hz, decay=.03):
        """An inharmonic plate, its housing and a brief contact transient."""
        # Excite the case, then the smaller flexing components. Detune
        # each strike independently so a debris cloud never phase-locks.
        hz *= self.rng.uniform(.96, 1.04)
        for mode, weight, sustain in ((1, .79, 1.), (1.57, .37, .77),
                                       (2.83, .24, .54), (4.42, .13, .36)):
            if hz * mode < 9700:
                self.tone(at, gain * weight, hz * mode, decay * sustain,
                          start=hz * mode * 1.09, bend=.003, attack=.0009)
        self.brush(at, .54 * gain, 820, 6200, .005, .0006)
        self.brush(at + .003, .25 * gain, 150, 650, decay * .63)

    def grit(self, at, duration, density, gain, low, high):
        """Small dry grains sliding under pressure, then losing energy."""
        for _ in range(density):
            u = self.rng.random()
            f = self.rng.uniform(low, high)
            level = gain * self.rng.uniform(.4, 1.) * (1. - .8 * u)
            self.brush(at + duration * u, level, .58 * f, 1.53 * f,
                       self.rng.uniform(.001, .006), .0005)

    def chips(self, at, count, gain, hz, seconds):
        """Scatter falling shards with gradually decreasing energy."""
        for _ in range(count):
            r = self.rng.random() ** 1.6
            self.strike(at + r * seconds, gain * (1 - .8 * r),
                        hz * self.rng.uniform(.63, 1.7), self.rng.uniform(.003, .015))

    def glass(self, at, gain, hz, decay):
        # Two slightly split modes give the UI a soft glass edge.
        self.tone(at, gain * .72, hz, decay, fm=.41, ratio=2.013, attack=.003)
        self.tone(at + .003, gain * .31, hz * 1.006, decay * .94, attack=.009)
        self.brush(at, gain * .12, 2100, 6700, .016)
        self.tone(at, gain * .24, hz * 2.005, decay * .84, attack=.003)
        self.tone(at, gain * .16, hz * 3.98, decay * .16)

    def render(self, room=.0, peak=.79):
        # Sparse early reflections off helmet, bulkheads or cave walls.
        # Scatter early returns, then absorb treble in the diffuse tail.
        wet = self.sound.copy()
        if room:
            t = self.t[:round(.184 * RATE)]
            ir = noise(self.rng, len(t), 140, 3700)
            ir *= ramp(t - .011, .024) * np.exp(-t / .042)
            ir /= np.linalg.norm(ir)
            n = len(wet) + len(ir) - 1
            tail = np.fft.irfft(np.fft.rfft(self.sound, n) * np.fft.rfft(ir, n), n)
            wet += room * .72 * tail[:len(wet)]
        for delay, scale in ((.023, .75), (.038, -.49), (.061, .42),
                             (.092, -.34), (.148, .22), (.217, .15)):
            k = round(delay * RATE)
            wet[k:] += room * scale * self.sound[:-k]
        # Smooth impact peaks before filtering. Pad to prevent the attack
        # bleeding through the circular filter into the end of quiet tails.
        padded = np.pad(np.tanh(wet), 2048)
        out = colour(padded, 30, 11000)[2048:-2048]
        out *= ramp(self.t, .0007) * ramp(self.t[::-1], .024)
        return self.name, master(out, peak)


def interface():
    # Most suit events share a D pentatonic pitch palette; descending
    # semitones and a sparking carrier are reserved for fault conditions.
    c = Cue("click", .095)
    c.strike(0, .41, 710, .009)
    c.tone(.009, .25, 1174, .011, start=1430)
    yield c.render(peak=.57)

    for opening in (True, False):
        c = Cue("ui-open" if opening else "ui-close", .29)
        c.brush(0, .11, 780, 5600, .054, .021)
        c.tone(0, .24, 880 if opening else 440, .063,
               start=360 if opening else 930, bend=.056, attack=.008)
        c.glass(.038, .43, 1174.66 if opening else 587.33, .049)
        c.strike(0, .28, 412, .014)
        yield c.render(.07, .63)

    c = Cue("pickup", .31)
    c.strike(0, .25, 360, .016)
    c.glass(.005, .46, 739.99, .034)
    c.glass(.046, .4, 1108.73, .053)
    yield c.render(.12, .67)

    c = Cue("coin", .69)
    for at, note in ((0, 880), (.075, 1318.5), (.18, 1760)):
        c.glass(at, .34, note, .113)
        c.tone(at, .15, note * .5, .068)
    c.brush(0, .056, 4100, 8200, .21, .078)
    yield c.render(.26, .67)

    c = Cue("research", 1.06)
    for i, note in enumerate([293.66, 440, 587.33, 739.99, 1108.73]):
        c.glass(i * .079, .44 - i * .032, note, .22)
        c.tone(i * .079, .16, note * 1.005, .17, attack=.042)
    c.brush(.12, .074, 2600, 7900, .23, .14)
    yield c.render(.32, .76)

    c = Cue("error", .33)
    for at, freq in ((0, 311), (.099, 293)):
        c.tone(at, .41, freq, .044, start=freq * 1.14, fm=1.1, ratio=3.002)
        c.brush(at, .09, 730, 2350, .038)
    yield c.render(.07, .65)

    c = Cue("alarm", .75)
    for at in [0, .203, .406]:
        c.tone(at, .4, 659.25, .052, start=490, bend=.009, attack=.01, fm=.37)
        c.tone(at, .3, 329.63, .072, attack=.011)
        c.brush(at, .06, 510, 950, .065)
    yield c.render(.13, .69)

    c = Cue("scan", .98)
    c.tone(0, .39, 1800, .142, start=220, bend=.154, fm=.5)
    c.tone(0, .49, 100, .141, start=210, attack=.012)
    c.brush(0, .111, 1500, 7900, .156, .052)
    for at, level in ((.163, .39), (.348, .2), (.578, .085)):
        c.glass(at, level, 1174.66, .077)
    yield c.render(.22, .74)


def tools():
    # Heel compression, rolling weight, toe and a fabric release.
    # The live material layer provides the actual floor texture.
    c = Cue("step", .265)
    c.brush(0, .35, 65, 255, .024, .004)
    c.tone(.002, .29, 76, .032, start=173, bend=.008)
    c.brush(.009, .14, 240, 1250, .026)
    c.brush(.047, .19, 115, 425, .032, .009)
    c.grit(.033, .073, 17, .063, 550, 2800)
    c.brush(.087, .069, 740, 4100, .037, .019)
    yield c.render(.063, .64)

    c = Cue("jump", .37)
    c.brush(0, .29, 110, 330, .037)
    c.brush(.012, .15, 700, 4700, .073, .043)
    c.tone(.023, .17, 540, .103, start=158, bend=.132, attack=.047, fm=.3)
    c.strike(.008, .17, 490, .026)
    yield c.render(.13, .72)

    c = Cue("land", .375)
    c.tone(0, .68, 62, .069, start=165, bend=.017)
    c.brush(0, .39, 75, 450, .056)
    c.brush(.011, .23, 820, 3600, .029)
    c.strike(.038, .36, 184)
    c.chips(.048, 13, .073, 630, .197)
    yield c.render(.16)

    # A short coil discharge sits inside the 220 ms mining cycle.
    c = Cue("dig", .215)
    c.tone(0, .28, 165, .032, start=1180, bend=.008, fm=.65)
    c.brush(.002, .22, 570, 3900, .023)
    c.tone(.007, .42, 97, .037, start=230, bend=.013)
    c.brush(.009, .19, 95, 640, .031)
    c.grit(.018, .086, 22, .092, 780, 4400)
    c.tone(.024, .085, 765, .051, start=320, bend=.059, attack=.014)
    yield c.render(.10, .68)

    c = Cue("break-block", .64)
    # Hairline cracks precede a lower, broader collapse. Stagger the
    # fragment rebounds to keep the main fracture intelligible.
    for at, strength in ((0, .34), (.014, .25), (.032, .45)):
        c.brush(at, strength, 440, 4500, .012, .0007)
        c.strike(at, strength * .6, 285, .024)
    c.tone(.026, .56, 61, .085, start=233, bend=.017)
    c.brush(.028, .43, 75, 490, .069)
    c.grit(.034, .18, 65, .118, 450, 4100)
    for at, count, level in ((.069, 12, .16), (.18, 8, .098), (.31, 6, .07)):
        c.chips(at, count, level, 661, .17)
    yield c.render(.21)

    c = Cue("place", .22)
    c.strike(0, .44, 250)
    c.tone(.002, .47, 117, .036, start=264, bend=.009)
    c.brush(.006, .21, 110, 680, .026)
    c.strike(.045, .27, 545, .019)
    yield c.render(.1, .75)

    c = Cue("insert", .242)
    c.brush(0, .2, 340, 1420, .029, .009)
    c.strike(.004, .29, 418, .016)
    c.strike(.047, .52, 204, .033)
    c.tone(.051, .24, 880, .03, start=557, bend=.007)
    yield c.render(.12, .69)

    c = Cue("open-chest", .576)
    c.strike(0, .44, 157, .062)
    c.strike(.053, .38, 404)
    c.brush(.05, .15, 1300, 5900, .078, .016)
    c.tone(.062, .14, 790, .075, start=305, bend=.1, fm=1.18)
    c.strike(.189, .28, 229, .036)
    c.glass(.201, .19, 880, .07)
    yield c.render(.19)

    c = Cue("craft", .6)
    for i, note in enumerate([294, 440, 586]):
        at = i * .058
        c.strike(at, .33, note, .028)
        c.brush(at, .08, 1500, 8000, .02)
    c.tone(.122, .28, 147, .055, start=370)
    c.glass(.164, .35, 880, .089)
    yield c.render(.24, .74)


def creatures():
    # A pitched glottal pulse train passes through three moving air-cavity
    # resonances. A second, slower voice enters as the falling call breaks.
    for name, duration, pitch, formants in (
        ("hover", .47, (390, 622, 470, 697, 530), (615, 1280, 2300)),
        ("creature-hit", .32, (282, 435, 254, 190, 147), (452, 1015, 1860)),
        ("creature-die", .84, (264, 328, 174, 123, 76), (400, 855, 1710)),
    ):
        c = Cue(name, duration)
        t = c.t
        u = t / duration
        freq = np.interp(u, [0, .09, .33, .51, 1], pitch)
        freq *= 1 + .039 * np.sin(TAU * t * 19) + .024 * noise(c.rng, len(t), 21, 74)
        phase = np.cumsum(freq) * TAU / RATE
        voice = np.zeros_like(t)
        for k in range(1, 14):
            envelope = sum(np.exp(-(((freq * k / f) - 1.08 + .26 * u) / .32) ** 2)
                           for f in formants)
            voice += np.sin(k * phase) * (.22 + envelope) / k
        if name == "creature-die":
            voice += .41 * np.sin(.51 * phase) * ramp(t, .29)
        # Breath follows the opening and closing of the throat.
        breath = noise(c.rng, len(t), 520, 3020)
        voice += .16 * breath * (.6 + .4 * np.sin(phase))
        voice *= .78 + .22 * np.sin(TAU * t * 31)
        c.layer(0, voice * ramp(t, .018) * (1 - u) ** 1.75)
        c.brush(.004, .082, 840, 3510, .21 * duration, .012)
        if name != "hover":
            c.brush(0, .31, 130, 449, .031)
        yield c.render(.29, .7)


def combat():
    c = Cue("hurt", .43)
    c.tone(0, .54, 82, .071, start=318, bend=.019, fm=.88)
    c.brush(0, .41, 125, 850, .047)
    c.strike(.012, .34, 319, .05)
    c.tone(.082, .29, 119, .093, start=208, fm=.71)
    yield c.render(.17)

    c = Cue("shoot", .26)
    c.tone(0, .55, 141, .044, start=1830, bend=.022, fm=.75)
    c.tone(.003, .49, 76, .052, start=331, bend=.014)
    c.brush(0, .2, 1350, 7500, .022)
    c.strike(.047, .13, 333)
    yield c.render(.16)

    c = Cue("laser-hit", .38)
    c.brush(0, .32, 580, 5300, .033)
    c.tone(.002, .52, 198, .054, start=1562, bend=.013, fm=1.66)
    c.tone(.018, .34, 111, .048, start=468)
    c.chips(.021, 18, .11, 1113, .204)
    yield c.render(.25)

    c = Cue("pulse", .698)
    c.tone(0, .54, 85, .113, start=629, bend=.067, fm=1.18)
    c.tone(.009, .44, 55, .134, start=194, bend=.028)
    c.tone(0, .3, 1280, .181, start=212, bend=.214, attack=.074, fm=.42)
    c.brush(.016, .128, 980, 7340, .162, .066)
    yield c.render(.31)

    c = Cue("explosion", 1.91)
    c.brush(0, .49, 500, 9100, .032, .0008)
    c.tone(.007, .65, 44, .215, start=294, bend=.048)
    c.brush(.011, .5, 66, 509, .23)
    c.brush(.011, .24, 40, 135, .434, .166)
    c.brush(.034, .25, 310, 2640, .133)
    c.chips(.053, 42, .137, 645, .79)
    for at in (.095, .212, .281, .472, .711):
        c.brush(at, .22 * (1 - at), 50, 248, .17, .025)
    yield c.render(.39, .87)


def flight():
    c = Cue("takeoff", 1.36)
    c.strike(0, .36, 157, .057)
    c.brush(.012, .22, 45, 280, .41, .091)
    c.brush(.029, .16, 720, 4820, .31, .153)
    for k, level in ((1, .37), (2, .16), (3, .11), (7, .046)):
        c.tone(.017, level, 159 * k, .392, start=52 * k, bend=.37, attack=.067)
    yield c.render(.24, .84)

    c = Cue("land-ship", .924)
    c.brush(0, .19, 60, 240, .19)
    c.tone(0, .42, 51, .17, start=160, bend=.119)
    for at in (.037, .076, .19):
        c.strike(at, .47, 139, .064)
        c.brush(at, .26, 96, 800, .045)
    c.brush(.185, .12, 1850, 6550, .14, .079)
    yield c.render(.26)

    c = Cue("dock", .853)
    for at in (0, .112):
        c.strike(at, .54, 131, .073)
        c.tone(at, .51, 55, .073, start=145)
        c.brush(at, .14, 260, 1440, .064)
    c.brush(.141, .14, 1300, 5500, .125, .051)
    c.glass(.22, .32, 587.33, .109)
    c.glass(.307, .28, 880, .098)
    yield c.render(.3)

    c = Cue("warp", 1.784)
    c.tone(0, .5, 45, .24, start=233, bend=.117, fm=.88)
    for k in (1., 1.51, 2.01):
        c.tone(0, .21 / k, 940 * k, .31, start=89 * k, attack=.177, bend=.464)
    c.brush(0, .2, 920, 7400, .294, .243)
    c.brush(.26, .44, 55, 458, .246, .034)
    c.tone(.255, .59, 43, .256, start=401, bend=.048)
    c.tone(.271, .2, 293.66, .38, start=1400, bend=.162, fm=.43)
    yield c.render(.31, .86)


def turbine(rng, jet):
    t = clock(3 if jet else 6)
    n = len(t)
    # Dry turbine pair at the centre, off-axis plumes moving independently.
    base = 112 if jet else 64
    phi = TAU * base * t + .42 * np.sin(TAU * 3 * t) + .17 * np.sin(TAU * 13 * t)
    motor = (.5 * np.sin(phi) + .34 * np.sin(phi * 2) +
             .13 * np.sin(phi * 3 + np.sin(TAU * t)) + .08 * np.sin(phi * 9))
    buffeting = noise(rng, n, 34, 244)
    whine = np.sin(TAU * base * 6 * t + 1.7 * np.sin(TAU * 2 * t))
    # A slower counter-rotor and pressure flutter share the loop period.
    pressure = noise(rng, n, .65, 3.5)
    casing = np.sin(TAU * (base - 3) * t + .32 * pressure)
    centre = (.78 * motor + .15 * casing + .41 * buffeting + .059 * whine)
    centre *= 1.0 + .052 * pressure
    if jet:
        centre *= .45
    sides = []
    for _ in range(2):
        air = noise(rng, n, 320, 4200) if jet else noise(rng, n, 255, 1450)
        vent = noise(rng, n, 85, 557)
        swirl = .98 + noise(rng, n, 1.1, 9.3) * .086
        rotor = .91 + .09 * np.sin(TAU * (27 if jet else 13) * t)
        sides.append(centre + (.17 * vent + (.21 if jet else .048) * air) * swirl * rotor)
    return np.column_stack(sides)


def storm(rng):
    t = clock(10)
    n = len(t)
    wind = noise(rng, n, 70, 560)
    mist = noise(rng, n, 870, 7300)
    swell = .95 + .13 * np.sin(TAU * t * .2) + .061 * np.sin(TAU * t * .7)
    gust = noise(rng, n, 28, 170) * (.5 + .5 * np.sin(TAU * .3 * t))
    bed = .29 * wind + .12 * mist + .15 * gust
    sides = []
    for _ in range(2):
        side = bed + .3 * noise(rng, n, 280, 1460) + .22 * noise(rng, n, 2100, 8100)
        # Drops splash on cloth, metal and puddles. Circular convolution
        # carries the decay of drops near the last frame over the seam.
        for hz, density, gain in ((645, 205, 1.), (1390, 885, .77), (2910, 2270, .52)):
            taps = np.zeros(n)
            points = rng.integers(0, n, density)
            np.add.at(taps, points, gain * rng.uniform(-1, 1, density))
            u = t[:2400]
            phase = glide(u, hz, hz * 1.64, .004)
            response = (np.sin(phase) + .86 * noise(rng, len(u), hz, hz * 2.4))
            response *= ramp(u, .0009) * np.exp(-u / .006)
            side += np.fft.irfft(np.fft.rfft(taps) * np.fft.rfft(response, n=n), n=n)
        sides.append(swell * side)
    return np.column_stack(sides)


def master(out, peak):
    if not np.isfinite(out).all() or rms(out) < .001:
        raise ValueError("Invalid synthesis")
    return np.rint(out * (32767 * peak / np.abs(out).max())).astype("<i2")


def loops():
    for name, peak in (("rain", .67), ("jet", .69), ("engine-loop", .74)):
        rng = np.random.default_rng(crc32(name.encode("ascii")))
        bed = storm(rng) if name == "rain" else turbine(rng, name == "jet")
        bed = np.tanh(.89 * bed)
        bed -= bed.mean(axis=0)
        # Put the playhead near a stereo zero crossing for immediate starts.
        power = (bed ** 2).sum(axis=1)
        start = np.argmin(power + np.roll(power, 1))
        yield name, master(np.roll(bed, -start, axis=0), peak)


def verify(name, pcm):
    data = pcm.astype(float) / 32768
    if not .02 < rms(data) < .35 or not .4 < np.max(np.abs(data)) < .88:
        raise ValueError(f"{name}: invalid level")
    if data.ndim == 2:
        for channel in data.T:
            if abs(channel[-1] - channel[0]) > 2 * rms(np.diff(channel)):
                raise ValueError(f"{name}: discontinuous loop")
            # No fades at loop boundaries; compare each 50 ms to the bed.
            if min(map(rms, np.split(channel, len(channel) // 1600))) < .45 * rms(channel):
                raise ValueError(f"{name}: gap in loop")
    elif data[0] or data[-1]:
        raise ValueError(f"{name}: unclamped endpoint")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true", help="verify bank without writing")
    parser.add_argument("--output", type=Path, default=AUDIO)
    args = parser.parse_args()
    if not args.check:
        args.output.mkdir(exist_ok=True, parents=True)
    paths = set()
    size = 0
    for group in (interface, tools, creatures, combat, flight, loops):
        for name, pcm in group():
            verify(name, pcm)
            payload = io.BytesIO()
            with wave.open(payload, "wb") as track:
                track.setparams((pcm.ndim, 2, RATE, len(pcm), "NONE", "PCM"))
                track.writeframes(pcm.tobytes())
            path = args.output / f"{name}.wav"
            if path in paths:
                raise ValueError(f"Duplicate cue {name}")
            paths.add(path)
            size += payload.tell()
            if args.check:
                if path.read_bytes() != payload.getvalue():
                    raise ValueError(f"{path} differs from synthesized sound")
            else:
                path.write_bytes(payload.getvalue())
            peak = np.max(np.abs(pcm.astype(float))) / 32768
            level = rms(pcm.astype(float) / 32768)
            print(f"{name:14} {len(pcm)/RATE:5.3f}s  peak {20*np.log10(peak):5.1f} dBFS"
                  f"  RMS {20*np.log10(level):5.1f} dBFS")
    if args.check:
        extras = set(args.output.glob("*")) - paths
        if extras:
            raise ValueError(f"Unexpected audio files: {extras}")
    print(f"{len(paths)} cues, {size:,} bytes")


if __name__ == "__main__":
    main()
