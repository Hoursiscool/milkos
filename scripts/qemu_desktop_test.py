#!/usr/bin/env python3
"""Boot the MILKOS graphical desktop in QEMU TCG, send keys via the QEMU monitor,
take screenshots and convert them from PPM to PNG."""
import os
import socket
import struct
import subprocess
import sys
import time
import zlib


def ppm_to_png(src, dst):
    with open(src, "rb") as f:
        data = f.read()
    parts = []
    i = 0
    while len(parts) < 4:
        while i < len(data) and data[i:i + 1].isspace():
            i += 1
        if data[i:i + 1] == b"#":
            while i < len(data) and data[i:i + 1] != b"\n":
                i += 1
            continue
        j = i
        while j < len(data) and not data[j:j + 1].isspace():
            j += 1
        parts.append(data[i:j])
        i = j
    i += 1
    magic, w, h, maxv = parts[0], int(parts[1]), int(parts[2]), int(parts[3])
    if magic != b"P6" or maxv != 255:
        raise RuntimeError(f"bad ppm header {parts}")
    pix = data[i:i + w * h * 3]
    raw = b"".join(b"\x00" + pix[y * w * 3:(y + 1) * w * 3] for y in range(h))

    def chunk(t, d):
        return struct.pack(">I", len(d)) + t + d + struct.pack(">I", zlib.crc32(t + d) & 0xffffffff)

    png = b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 2, 0, 0, 0)) + chunk(b"IDAT", zlib.compress(raw, 6)) + chunk(b"IEND", b"")
    with open(dst, "wb") as f:
        f.write(png)
    return w, h, pix


def sampled_colors(pix):
    n = len(pix) // 3
    step = max(1, n // 5000)
    colors = set()
    for k in range(0, n, step):
        colors.add(pix[k * 3:k * 3 + 3])
    return len(colors)


class Hmp:
    def __init__(self, path):
        self.s = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
        last = None
        for _ in range(150):
            try:
                self.s.connect(path)
                last = None
                break
            except OSError as e:
                last = e
                time.sleep(0.2)
        if last is not None:
            raise last
        self.s.settimeout(0.5)
        self.buf = b""
        self.read_prompt(10.0)

    def read_prompt(self, timeout=10.0):
        end = time.time() + timeout
        marker = b"(qemu) "
        while time.time() < end:
            if marker in self.buf:
                out = self.buf.split(marker)[-1]
                self.buf = b""
                return out.decode("utf-8", "replace")
            try:
                d = self.s.recv(65536)
                if not d:
                    break
                self.buf += d
            except socket.timeout:
                continue
        out = self.buf
        self.buf = b""
        return out.decode("utf-8", "replace")

    def cmd(self, c, wait=0.4):
        self.s.sendall((c + "\n").encode())
        time.sleep(wait)
        return self.read_prompt(20.0)


def main():
    kernel, initrd, disk, outdir = sys.argv[1:5]
    outdir = os.path.abspath(outdir)
    os.makedirs(outdir, exist_ok=True)
    sock = os.path.join(outdir, "monitor.sock")
    if os.path.exists(sock):
        os.unlink(sock)
    serial = os.path.join(outdir, "desktop-serial.log")
    if os.path.exists(serial):
        os.unlink(serial)
    cmd = [
        "qemu-system-x86_64", "-accel", "tcg", "-m", "512M", "-no-reboot", "-display", "none",
        "-kernel", kernel, "-initrd", initrd,
        "-append", "console=ttyS0 rdinit=/init milkos.mode=desktop milkos.disk=/dev/vda loglevel=3",
        "-drive", f"file={disk},format=raw,if=virtio",
        "-vga", "none", "-device", "bochs-display",
        "-serial", f"file:{serial}",
        "-monitor", f"unix:{sock},server,nowait",
    ]
    p = subprocess.Popen(cmd, stdout=subprocess.DEVNULL, stderr=subprocess.STDOUT)

    def serial_text():
        try:
            with open(serial, "rb") as f:
                return f.read().decode("utf-8", "replace")
        except FileNotFoundError:
            return ""

    ok = False
    deadline = time.time() + 240
    while time.time() < deadline:
        t = serial_text()
        if "MILKDESK-READY" in t and "MILKDESK-RENDER" in t:
            ok = True
            break
        if "Kernel panic" in t:
            break
        if p.poll() is not None:
            break
        time.sleep(1.5)
    if not ok:
        print("DESKTOP-TEST-FAIL milkdesk did not render")
        print(serial_text()[-6000:])
        if p.poll() is None:
            p.kill()
        return 1

    try:
        h = Hmp(sock)
    except Exception as e:
        print("DESKTOP-TEST-FAIL monitor connect:", e)
        print(serial_text()[-6000:])
        p.kill()
        return 1

    time.sleep(2.0)
    shots = []

    def shot(name):
        ppm = os.path.join(outdir, name + ".ppm")
        png = os.path.join(outdir, name + ".png")
        h.s.sendall((f"screendump {ppm}\n").encode())
        for _ in range(80):
            if os.path.exists(ppm) and os.path.getsize(ppm) > 100:
                break
            time.sleep(0.25)
        h.read_prompt(20.0)
        w, hgt, pix = ppm_to_png(ppm, png)
        ncol = sampled_colors(pix)
        shots.append((name, w, hgt, ncol))
        print(f"SHOT {name}: {w}x{hgt} sampled_colors={ncol}")
        os.unlink(ppm)
        return ncol

    def key(k, wait=0.35):
        h.cmd(f"sendkey {k}", wait=wait)

    shot("00-desktop")
    key("f1")
    time.sleep(0.8)
    shot("01-start-menu")
    key("f1", wait=0.6)
    key("f2")
    time.sleep(1.5)
    shot("02-files")
    key("f3")
    time.sleep(1.5)
    shot("03-terminal")
    key("v")
    key("e")
    key("r")
    key("ret")
    time.sleep(1.0)
    shot("04-terminal-ver")
    key("f4")
    time.sleep(1.0)
    shot("05-calculator")
    key("f5")
    time.sleep(1.0)
    shot("06-monitor")
    key("f1")
    time.sleep(0.8)
    shot("07-start-menu-over-windows")
    key("esc", wait=0.5)
    t = serial_text()
    print("----- milkdesk serial log (tail) -----")
    print(t[-3000:])
    must = ["MILKDESK-READY", "MILKDESK-OPEN FILES", "MILKDESK-OPEN TERMINAL", "MILKDESK-OPEN CALCULATOR", "MILKDESK-OPEN SYSTEM MONITOR"]
    missing = [m for m in must if m not in t]
    blank = [s for s in shots if s[3] < 25]
    h.cmd("quit", wait=0.8)
    try:
        p.wait(timeout=6)
    except subprocess.TimeoutExpired:
        p.kill()
    if missing or len(shots) < 8 or blank:
        print("DESKTOP-TEST-FAIL missing=%s shots=%d blank=%s" % (missing, len(shots), [b[0] for b in blank]))
        return 1
    print("DESKTOP-TEST-PASS shots=%d" % len(shots))
    return 0


if __name__ == "__main__":
    sys.exit(main())
