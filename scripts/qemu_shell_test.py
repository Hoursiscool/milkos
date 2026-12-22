#!/usr/bin/env python3
"""Boot MILKOS in shell mode under QEMU TCG and drive the serial console."""
import os
import select
import subprocess
import sys
import time


def main():
    kernel, initrd, disk, logpath = sys.argv[1:5]
    logpath = os.path.abspath(logpath)
    os.makedirs(os.path.dirname(logpath), exist_ok=True)
    cmd = [
        "qemu-system-x86_64", "-accel", "tcg", "-m", "512M", "-display", "none", "-no-reboot",
        "-kernel", kernel, "-initrd", initrd,
        "-append", "console=ttyS0 rdinit=/init milkos.mode=shell milkos.disk=/dev/vda loglevel=4",
        "-drive", f"file={disk},format=raw,if=virtio",
        "-serial", "stdio",
    ]
    p = subprocess.Popen(cmd, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
    os.set_blocking(p.stdout.fileno(), False)
    commands = ["help", "ver", "drives", "fsckfs /dev/vda", "lsfs /dev/vda /",
                "catfs /dev/vda /etc/motd", "torrent /etc/motd", "mem", "poweroff"]
    buf = b""
    log = open(logpath, "wb")
    deadline = time.time() + 180
    started = False
    idx = 0
    next_send = 0.0
    try:
        while time.time() < deadline:
            r, _, _ = select.select([p.stdout], [], [], 0.1)
            if r:
                try:
                    chunk = os.read(p.stdout.fileno(), 8192)
                except BlockingIOError:
                    chunk = b""
                if not chunk:
                    if p.poll() is not None:
                        break
                    continue
                buf += chunk
                log.write(chunk)
                log.flush()
            if p.poll() is not None:
                break
            now = time.time()
            if not started and b"milkos:~#" in buf:
                started = True
                next_send = now + 0.5
            if started and idx < len(commands) and now >= next_send:
                p.stdin.write((commands[idx] + "\n").encode())
                p.stdin.flush()
                idx += 1
                next_send = now + 1.0
        if p.poll() is None and idx >= len(commands):
            try:
                p.wait(timeout=10)
            except subprocess.TimeoutExpired:
                pass
        # drain remaining output
        for _ in range(20):
            r, _, _ = select.select([p.stdout], [], [], 0.1)
            if not r:
                break
            try:
                chunk = os.read(p.stdout.fileno(), 8192)
            except BlockingIOError:
                break
            if not chunk:
                break
            buf += chunk
            log.write(chunk)
    finally:
        log.close()
        if p.poll() is None:
            p.kill()
        try:
            p.wait(timeout=5)
        except Exception:
            pass
    text = buf.decode("utf-8", "replace")
    must = [
        "MILKOS shell 0.1.0",
        "commands: help ver ls",
        "MILKOS 0.1.0 (Linux kernel",
        "MILKDRIVE label=MILKTEST",
        "fsck=true",
        "fsckfs: ok=true",
        "welcome.txt",
        "Welcome to the MILKOS beta storage test.",
        "verify_ok=true",
        "memory: total=",
        "powering off",
    ]
    missing = [m for m in must if m not in text]
    if not started or missing:
        print("SHELL-TEST-FAIL started=%s missing=%s" % (started, missing))
        print(text[-5000:])
        return 1
    print("SHELL-TEST-PASS commands_run=%d" % len(commands))
    return 0


if __name__ == "__main__":
    sys.exit(main())
