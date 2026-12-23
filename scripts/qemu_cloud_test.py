#!/usr/bin/env python3
"""MILKOS Cloud test: run milkserv on the CI runner, boot a diskless MILKOS client VM in QEMU,
check the remote desktop and remote keys, verify cloud storage, then check the offline screen."""
import os
import re
import shutil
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


def free_port():
    s = socket.socket()
    s.bind(("127.0.0.1", 0))
    p = s.getsockname()[1]
    s.close()
    return p


class CloudTest:
    def __init__(self, out, bindir):
        self.out = os.path.abspath(out)
        self.bindir = os.path.abspath(bindir)
        self.logs = os.path.join(self.out, "logs")
        self.shots_dir = os.path.join(self.out, "screenshots")
        os.makedirs(self.logs, exist_ok=True)
        os.makedirs(self.shots_dir, exist_ok=True)
        self.kernel = os.path.join(self.out, "vmlinuz-virt")
        self.initrd = os.path.join(self.out, "initramfs.cpio.gz")
        self.data_dir = os.path.join(self.out, "cloud-data")
        self.server_log = os.path.join(self.logs, "cloud-server.log")
        self.server = None
        self.server_log_f = None
        self.token = "ci-cloud-token-7f3a"
        self.port = free_port()
        self.shots = []

    def read(self, path):
        try:
            with open(path, "rb") as f:
                return f.read().decode("utf-8", "replace")
        except FileNotFoundError:
            return ""

    def wait_log(self, path, needles, timeout, label):
        end = time.time() + timeout
        while time.time() < end:
            text = self.read(path)
            if all(n in text for n in needles):
                return text
            if "Kernel panic" in text:
                break
            time.sleep(1.0)
        text = self.read(path)
        raise RuntimeError(f"timeout waiting for {label} ({needles}); log tail:\n{text[-3000:]}")

    def start_server(self):
        shutil.rmtree(self.data_dir, ignore_errors=True)
        if os.path.exists(self.server_log):
            os.unlink(self.server_log)
        serv = os.path.join(self.bindir, "milkserv")
        self.server_log_f = open(self.server_log, "wb")
        # Listening on the CI runner only. The QEMU client reaches the host through slirp at 10.0.2.2.
        self.server = subprocess.Popen(
            [serv, "--listen", f"0.0.0.0:{self.port}", "--data-dir", self.data_dir, "--token", self.token,
             "--width", "1280", "--height", "800"],
            stdout=self.server_log_f, stderr=subprocess.STDOUT)
        self.wait_log(self.server_log, ["MILKSERV-LISTEN"], 40, "milkserv listen")
        print("SERVER-START-LOG:")
        print(self.read(self.server_log).strip())

    def stop_server(self):
        if self.server is not None and self.server.poll() is None:
            self.server.terminate()
            try:
                self.server.wait(timeout=5)
            except subprocess.TimeoutExpired:
                self.server.kill()
                self.server.wait(timeout=5)
        if self.server_log_f is not None:
            try:
                self.server_log_f.close()
            except Exception:
                pass
            self.server_log_f = None

    def start_vm(self, name, server_arg):
        sock = os.path.join(self.logs, f"cloud-{name}-monitor.sock")
        if os.path.exists(sock):
            os.unlink(sock)
        serial = os.path.join(self.logs, f"cloud-{name}-serial.log")
        if os.path.exists(serial):
            os.unlink(serial)
        # No -drive: the client VM has no local disk at all.
        cmd = [
            "qemu-system-x86_64", "-accel", "tcg", "-m", "512M", "-no-reboot", "-display", "none",
            "-kernel", self.kernel, "-initrd", self.initrd,
            "-append", f"console=ttyS0 rdinit=/init milkos.mode=client milkos.server={server_arg} milkos.token={self.token} milkos.name=qemu-{name} milkos.ip=10.0.2.15 milkos.gw=10.0.2.2 loglevel=3",
            "-vga", "none", "-device", "bochs-display",
            "-netdev", "user,id=n0", "-device", "virtio-net-pci,netdev=n0",
            "-serial", f"file:{serial}",
            "-monitor", f"unix:{sock},server,nowait",
        ]
        p = subprocess.Popen(cmd, stdout=subprocess.DEVNULL, stderr=subprocess.STDOUT)
        return p, serial, sock

    def kill_vm(self, p, sock=None, h=None):
        if p.poll() is None:
            if h is not None:
                try:
                    h.cmd("quit", wait=0.6)
                except Exception:
                    pass
            elif sock and os.path.exists(sock):
                try:
                    h2 = Hmp(sock)
                    h2.cmd("quit", wait=0.6)
                except Exception:
                    pass
            try:
                p.wait(timeout=6)
            except subprocess.TimeoutExpired:
                p.kill()
                try:
                    p.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    pass

    def shot(self, h, name):
        ppm = os.path.join(self.shots_dir, name + ".ppm")
        png = os.path.join(self.shots_dir, name + ".png")
        if os.path.exists(ppm):
            os.unlink(ppm)
        h.s.sendall((f"screendump {ppm}\n").encode())
        for _ in range(80):
            if os.path.exists(ppm) and os.path.getsize(ppm) > 100:
                break
            time.sleep(0.25)
        h.read_prompt(20.0)
        w, hgt, pix = ppm_to_png(ppm, png)
        ncol = sampled_colors(pix)
        self.shots.append((name, w, hgt, ncol))
        print(f"SHOT {name}: {w}x{hgt} sampled_colors={ncol}")
        os.unlink(ppm)
        return ncol

    def run(self):
        ok = False
        try:
            self.start_server()
            p, serial, sock = self.start_vm("client", f"10.0.2.2:{self.port}")
            h = None
            try:
                self.wait_log(serial, ["MILKCLIENT-CONNECTED", "MILKCLIENT-FRAME"], 260, "client connected and frames")
                print(self.read(serial)[-1800:])
                ser = self.read(self.server_log)
                if "MILKSERV-CLIENT auth=ok client=qemu-client" not in ser:
                    raise RuntimeError("server did not log the authenticated client")
                if "resumed=false" not in ser:
                    raise RuntimeError("first connection should be a new session")
                h = Hmp(sock)
                time.sleep(1.5)
                n0 = self.shot(h, "cloud-00-client-desktop")
                # F2 = Files: shows the cloud MILKDRIVE stored on the server.
                h.cmd("sendkey f2", wait=1.0)
                self.wait_log(self.server_log, ["MILKDESK-OPEN FILES"], 30, "Files opened by remote key")
                time.sleep(1.5)
                self.shot(h, "cloud-01-client-files")
                # F3 = Terminal; type "ver" + Enter.
                h.cmd("sendkey f3", wait=1.0)
                self.wait_log(self.server_log, ["MILKDESK-OPEN TERMINAL"], 30, "Terminal opened by remote key")
                for k in ["v", "e", "r", "ret"]:
                    h.cmd(f"sendkey {k}", wait=0.3)
                time.sleep(2.0)
                self.shot(h, "cloud-02-client-terminal")
                text = self.read(serial)
                frames = [int(m) for m in re.findall(r"MILKCLIENT-FRAME n=(\d+)", text)]
                if not frames or max(frames) < 3:
                    raise RuntimeError(f"client did not log enough frames: {text[-1500:]}")
                if n0 < 25:
                    raise RuntimeError("client desktop screenshot looks blank")
            finally:
                self.kill_vm(p, sock, h)
            # Offline screen: no server listens on this port.
            dead_port = free_port()
            while dead_port == self.port:
                dead_port = free_port()
            p2, serial2, sock2 = self.start_vm("offline", f"10.0.2.2:{dead_port}")
            h2 = None
            try:
                self.wait_log(serial2, ["MILKCLIENT-OFFLINE-SCREEN", "MILKCLIENT-RETRY"], 220, "offline screen")
                h2 = Hmp(sock2)
                time.sleep(0.5)
                n1 = self.shot(h2, "cloud-03-client-offline")
                if n1 < 25:
                    raise RuntimeError("offline screenshot looks blank")
                print(self.read(serial2)[-1500:])
            finally:
                self.kill_vm(p2, sock2, h2)
            # Cloud storage check on the host (the simulated cloud server disk).
            drive = os.path.join(self.data_dir, "drives", "system.milkdrive")
            if not os.path.isfile(drive):
                raise RuntimeError("cloud data dir has no system.milkdrive")
            txt = subprocess.run([os.path.join(self.bindir, "milkdrive"), "fsck", drive], check=True,
                                 capture_output=True, text=True).stdout
            print(txt.strip())
            with open(os.path.join(self.logs, "cloud-drive-fsck.txt"), "w") as f:
                f.write(txt)
            if "ok=true" not in txt:
                raise RuntimeError("cloud drive fsck failed")
            self.stop_server()
            sl = self.read(self.server_log)
            for marker in ["MILKSERV-DATA", "MILKSERV-LISTEN", "MILKSERV-FRAME", "MILKSERV-CLIENT-DISCONNECT"]:
                if marker not in sl:
                    raise RuntimeError(f"server log missing {marker}")
            blank = [s for s in self.shots if s[3] < 25]
            if len(self.shots) < 4 or blank:
                raise RuntimeError(f"bad screenshots: shots={len(self.shots)} blank={[b[0] for b in blank]}")
            print("CLOUD-TEST-PASS shots=%d" % len(self.shots))
            ok = True
        except Exception as e:
            print("CLOUD-TEST-FAIL:", e)
            print("----- server log tail -----")
            print(self.read(self.server_log)[-3000:])
            for name in ("cloud-client-serial.log", "cloud-offline-serial.log"):
                print(f"----- {name} tail -----")
                print(self.read(os.path.join(self.logs, name))[-2500:])
        finally:
            self.stop_server()
        return 0 if ok else 1


def main():
    if len(sys.argv) < 3:
        print("usage: qemu_cloud_test.py <out_dir> <bin_dir>")
        return 2
    return CloudTest(sys.argv[1], sys.argv[2]).run()


if __name__ == "__main__":
    sys.exit(main())
