# MILKOS beta 0.1.0 - status and compatibility report

This report lists what was verified in cloud CI and what is not built. It is written to be checked: every "verified" item names the test that produced it.

## Cloud verification

Run `51128056475` (commit `423887c`, workflow `MILKOS Cloud CI`) passed all jobs on GitHub-hosted runners:

- `Rust tests and static musl userland`: `cargo test --workspace`, static musl release build, host CLI smoke test.
- `Image build and QEMU VM tests`: image build, test-mode boot, shell test, desktop test with screenshots, ISO BIOS and UEFI boot tests.
- `Native Windows probe (windows-latest)`: `winprobe.exe` built and run on Windows.
- `Windows EXE compatibility check under Wine`: `winprobe.exe` built with mingw and run under Wine on Ubuntu.

## Verified components

| Component | Verified behavior | Test evidence |
|---|---|---|
| Kernel and boot | Alpine `linux-virt` 7.3.10-0-virt boots in QEMU; Rust `/init` mounts devtmpfs/proc/sysfs/devpts/tmpfs and loads 15 kernel modules | `test-serial.log`: `[test] kernel=7.3.10-0-virt arch=x86_64`, `kernel modules loaded: 15`, `MILKOS-TEST-PASS` |
| MILKDRIVE | 8 MiB test drive created on host, read in guest, written in guest, fsck ok on host after boot | `MILKDRIVE-OK label=MILKTEST version=1 payload_blocks=2048`, `host-readback.txt` |
| MilkFS | Mount, fsck, directory listing, read `/etc/motd`, write `/hello-from-boot.txt`, fsck after write | `MILKFS-OK ... files=6 dirs=3`, `MILKFS-READ-OK bytes=75`, `MILKFS-WRITE-OK files=7` |
| Torrent engine | Metainfo create/parse, info hash roundtrip, piece verification, corruption detection, magnet parse | `TORRENT-OK pieces=1 info_hash=...` |
| Text shell | `help ver drives fsckfs lsfs catfs torrent mem poweroff` | `SHELL-TEST-PASS commands_run=9` |
| Desktop `milkdesk` | 1280x800x32 framebuffer, wallpaper, icons, taskbar, start menu, Files, Terminal, Calculator, System Monitor; F1-F5 keys and typed `ver` command | `DESKTOP-TEST-PASS shots=8`, `MILKDESK-OPEN FILES/TERMINAL/CALCULATOR/SYSTEM MONITOR`, screenshots `00-desktop` ... `07-start-menu-over-windows` |
| ISO BIOS boot | GRUB 2.14 -> kernel -> init -> desktop | `ISO-bios-TEST-PASS` |
| ISO UEFI boot | OVMF -> GRUB 2.14 -> kernel -> init -> desktop | `ISO-uefi-TEST-PASS`, log shows `BdsDxe: starting Boot0002 "UEFI QEMU DVD-ROM"` |
| Windows probe (native) | `winprobe.exe` (Rust PE) checks env var, temp dir, file I/O, arithmetic | `WINPROBE-PASS` on windows-latest |
| Windows probe (Wine) | Same PE runs under wine64 on Ubuntu | `WINPROBE-PASS` in `wine-run.log` |

## Not verified / not built

- Physical hardware boot, GPU acceleration, audio, networking, Wi-Fi, Bluetooth, USB storage.
- Disk installer, dual-boot, Windows boot preservation, recovery tools (beta item).
- Wine/Proton/DXVK/VKD3D inside MILKOS; EXE/MSI installation; virtual C: environments.
- Windows applications: FL Studio, VST2/VST3, MIDI tools, audio editors, games, 32-bit apps, installers - none tested.
- Full GUI app suite, download manager, full torrent download/seeding loop.
- MilkFS journaling, permissions, ownership, timestamps, repair, kernel driver.
- User accounts, firewall, sandboxing, malware scanning, secure updates.
- 3,000-step tutorial, 2,000-page manual.

## Windows compatibility report

- What was tested: a single small Rust PE program (`winprobe.exe`, x86_64-pc-windows-gnu) that reads an environment variable, creates a temp directory, writes and reads a file, and checks arithmetic. It passed on a native Windows runner and under Wine on Linux.
- What this shows: basic Win32 file and environment APIs work under Wine for this program.
- What this does not show: that any real Windows application or installer works. MILKOS itself does not ship Wine yet, so no Windows program can run inside MILKOS beta.
- No universal compatibility is claimed. Windows-only drivers, ASIO, hardware audio interfaces and unsupported plugins are outside the scope of this beta.

## Cloud limitations found

- Freebuff has no cloud computer or cloud VM, and its site hosting cannot boot kernels.
- The available cloud implementation is GitHub: public repository, GitHub-hosted Actions runners (Ubuntu and Windows), Actions artifacts and Releases. Runners are ephemeral; artifacts expire after 90 days; Releases keep the beta files.
- No cloud IaaS account (for example a rented VM) is connected, so no persistent cloud VM exists.

## Security notes for the beta

- MILKOS beta runs as a single root user from RAM. There is no login, firewall or sandbox.
- No MILKOS component executes downloaded files automatically.
- The beta never writes to a physical disk unless the user explicitly attaches one to a VM.
