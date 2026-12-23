# MILKOS beta 0.2.0-cloud-alpha - status and compatibility report

This report lists what was verified in cloud CI and what is not built. Every "verified" item names the test that produced it.

## Cloud verification

Run `51222862106` (commit `e255e5c`, workflow `MILKOS Cloud CI`) passed all jobs on GitHub-hosted runners:

- `Rust tests and static musl userland`: `cargo test --workspace` (includes `crates/milkserver/tests/cloud_session.rs`), static musl release build of all binaries including `milkserv`, `milkclient`, `milkwin`, host CLI smoke test.
- `Image build and QEMU VM tests`: image build, test-mode boot, shell test, desktop test with screenshots, **cloud server and diskless client VM test**, ISO BIOS and UEFI boot tests.
- `Native Windows probe (windows-latest)`: `winprobe.exe` built and run on Windows.
- `Windows EXE compatibility check under Wine`: `winprobe.exe` under Wine and `milkwin` Wine environment test (Wine 10.0, Ubuntu 24.04).
- The `Publish MILKOS beta release` job is skipped on push and runs only on manual dispatch with a tag.

Run `51233415777` (commit `a1045eb`) repeated the full pipeline after the torrent transfer engine was added; all jobs passed on GitHub-hosted runners. Its `Rust tests and static musl userland` job ran `cargo test --workspace` including the 7 tests in `crates/milktorrent/tests/transfer.rs` (all passed), built the static musl binaries, and passed the extended host smoke test with the real tracker + seeder + downloader loop in tracker announce mode and direct `--peer` mode (`HOST-TORRENT-TRANSFER-PASS` before `HOST-SMOKE-PASS`). The image, QEMU VM, ISO, Windows probe and Wine jobs also passed.

Run `51235416227` (commit `2dcf62bf`) repeated the full pipeline after the stalled-peer timeout fix; all jobs passed on GitHub-hosted runners. Its `Rust tests and static musl userland` job ran `cargo test --workspace` including the 8 tests in `crates/milktorrent/tests/transfer.rs` (new `stalled_peer_times_out` test) and passed the same host smoke loop (`HOST-TORRENT-TRANSFER-PASS`). The image, QEMU VM, ISO, Windows probe and Wine jobs also passed. The docs-only commit `a8d7cd4` after it used `[skip ci]`.

Base OS version is 0.1.0; the new cloud binaries print version 0.2.0. Earlier run `51128056475` verified the base OS (commit `423887c`).

## Verified components

| Component | Verified behavior | Test evidence |
|---|---|---|
| Kernel and boot | Alpine `linux-virt` 7.3.10-0-virt boots in QEMU; Rust `/init` mounts devtmpfs/proc/sysfs/devpts/tmpfs and loads kernel modules | `test-serial.log`: `[test] kernel=7.3.10-0-virt arch=x86_64`, `MILKOS-TEST-PASS`; client mode loaded 18 modules including `virtio_net` |
| MILKDRIVE | 8 MiB test drive created on host, read in guest, written in guest, fsck ok on host after boot | `MILKDRIVE-OK label=MILKTEST version=1 payload_blocks=2048`, `host-readback.txt` |
| MilkFS | Mount, fsck, directory listing, read `/etc/motd`, write `/hello-from-boot.txt`, fsck after write | `MILKFS-OK ... files=6 dirs=3`, `MILKFS-READ-OK bytes=75`, `MILKFS-WRITE-OK files=7` |
| Torrent engine | Metainfo create/parse, info hash roundtrip, piece verification, corruption detection, magnet parse | `TORRENT-OK pieces=1 info_hash=...`; `cargo test -p milktorrent` (engine tests) |
| Torrent transfer | HTTP tracker announce, seeder + downloader over loopback TCP, 16 KiB pipelined blocks, SHA-1 check per piece before write, corrupt peer rejected and piece re-fetched from a good peer, stalled peer dropped after the timeout (keep-alive-only peer test), resume of valid on-disk pieces, single-file and multi-file torrents, unsafe path rejection, seeder refuses corrupt source, tracker peer list and stopped event | `cargo test --workspace` (`crates/milktorrent/tests/transfer.rs`: 8 tests passed locally on Windows, in cloud CI run `51233415777` (7 tests) and run `51235416227` (8 tests)); host CLI smoke in run `51233415777` and rerun in run `51235416227`: `DOWNLOAD-OK pieces=5 ... bad_piece_hashes=0 bytes=300000`, `SEED-OK connections=1 requests=19 bytes_uploaded=300000`, `TRACKER-OK requests=2`, `HOST-TORRENT-TRANSFER-PASS` (tracker announce mode and direct `--peer` mode) |
| Text shell | `help ver drives fsckfs lsfs catfs torrent mem poweroff` | `SHELL-TEST-PASS commands_run=9` |
| Desktop `milkdesk` (local) | 1280x800x32 framebuffer, wallpaper, icons, taskbar, start menu, Files, Terminal, Calculator, System Monitor; F1-F5 keys and typed `ver` command | `DESKTOP-TEST-PASS shots=8`, `MILKDESK-OPEN FILES/TERMINAL/CALCULATOR/SYSTEM MONITOR`, screenshots `00-desktop` ... `07-start-menu-over-windows` |
| Cloud server `milkserv` | Runs `milkdesk` in a memory framebuffer, stores data in `--data-dir` (`drives/system.milkdrive` labeled `MILKCLOUD`, 16 MiB), authenticates clients, streams frames, applies remote input | `cloud-server.log`: `MILKSERV-START version=0.2.0 protocol=1`, `MILKSERV-LISTEN ... auth=challenge-sha1`, `MILKSERV-CLIENT auth=ok client=qemu-client ... resumed=false`, frames 1-12 delivered, `MILKDESK-OPEN FILES`, `MILKDESK-OPEN TERMINAL`; `cloud-drive-fsck.txt`: `fsck: ok=true files=5 dirs=3 used_blocks=19 free_blocks=4077 errors=0` |
| Cloud session integration test | Bad token rejected; authenticated client receives frames; F3 opens Terminal; reconnect resumes session (`resumed=true`); F4 opens Calculator; Ping/Pong; cloud drive fsck | `cargo test --workspace` (`crates/milkserver/tests/cloud_session.rs`) |
| Cloud client `milkclient` (diskless VM) | Booted with `-kernel`/`-initrd` and **no `-drive`**; configured eth0 10.0.2.15/24 gw 10.0.2.2; connected to server at 10.0.2.2; rendered 1280x800 frames to `/dev/fb0`; forwarded monitor keys (F2, F3, v, e, r, Enter) | `cloud-client-serial.log`: `MILKCLIENT-CONNECTED ... resumed=false size=1280x800`, `MILKCLIENT-INPUT /dev/input/event0`, `MILKCLIENT-FRAME n=1 size=1280x800`; screenshots `cloud-00-client-desktop.png`, `cloud-01-client-files.png`, `cloud-02-client-terminal.png` (Terminal shows `MILK> ver` and `MILKOS 0.1.0 - LINUX 7.3.10-0-VIRT-X86_64`) |
| Client offline screen | Second diskless VM booted with no server listening drew the error screen and retried | `cloud-offline-serial.log`: `MILKCLIENT-OFFLINE-SCREEN attempt=1 reason=CONNECT ... Connection refused`, `MILKCLIENT-RETRY`; screenshot `cloud-03-client-offline.png` shows `NO CLOUD CONNECTION` |
| Wine environments `milkwin` | Create env with 2 GB metadata allocation, list, info, duplicate, run EXE, install MSI with `msiexec /i`, list apps, run installed EXE, uninstall MSI (installed file removed), backup, restore to new env, delete refuses without `--yes`, delete succeeds with `--yes` | `milkwin-run.log` (Wine 10.0 on Ubuntu): `WINPROBE-PASS`, `MILKWIN-INSTALL-MSI ... exit=0`, `MILKWIN-UNINSTALL-MSI ... exit=0`, `MILKWIN-ENV-RESTORED`, `MILKWIN-TEST-PASS`; `milkprobe.msi` built with `wixl` (430080 bytes) |
| ISO BIOS boot | GRUB 2.14 -> kernel -> init -> desktop | `ISO-bios-TEST-PASS` |
| ISO UEFI boot | OVMF -> GRUB 2.14 -> kernel -> init -> desktop | `ISO-uefi-TEST-PASS`, log shows `BdsDxe: starting Boot0002 "UEFI QEMU DVD-ROM"` |
| Windows probe (native) | `winprobe.exe` (Rust PE) checks env var, temp dir, file I/O, arithmetic | `WINPROBE-PASS` on windows-latest |
| Windows probe (Wine) | Same PE runs under wine64 on Ubuntu | `WINPROBE-PASS` in `wine-run.log` |

## Not verified / not built

- Physical hardware boot, GPU acceleration, audio, Wi-Fi, Bluetooth, USB storage.
- A persistent cloud host: no always-on VM exists. `milkserv` ran only for the length of the CI test on the runner. Daily use needs a cloud VM from a provider of your choice.
- Encrypted transport (TLS): not built. Login is SHA-1 challenge-response over plain TCP. Frames and input are not encrypted.
- Reconnect across a server restart: the session is kept in server memory only, so a server restart loses it.
- DHCP boot (`milkos.dhcp=1`): implemented with `udhcpc` in the init, not covered by the CI test (CI used a static address).
- Remote audio and MIDI streaming; streaming Wine GUI apps to `milkclient`; DXVK, VKD3D-Proton, Proton, Wine inside the MILKOS image.
- Windows applications: FL Studio, VST2/VST3, MIDI tools, audio editors, games, 32-bit-only apps, real commercial installers - none tested. Only a tiny Rust console probe and a minimal MSI built in CI were tested.
- Hard storage quotas in `milkwin`: `--mb` is stored metadata reported by `env-info`.
- Disk installer, dual-boot, Windows boot preservation, recovery tools (beta item).
- Download Manager GUI (the desktop Torrent app still only verifies the demo torrent), torrent scheduling and priorities, multi-peer swarms (peers are tried one at a time), HTTPS/UDP trackers, DHT, peer exchange, magnet metadata exchange, peer encryption, web seeds, upload rate limits.
- Full GUI app suite.
- MilkFS journaling, permissions, ownership, timestamps, repair, kernel driver.
- User accounts, per-user storage isolation, firewall, sandboxing, malware scanning, secure updates.
- 3,000-step tutorial, 2,000-page manual.

## Windows compatibility report

- What was tested: a small Rust PE program (`winprobe.exe`, x86_64-pc-windows-gnu) that reads an environment variable, creates a temp directory, writes and reads a file, and checks arithmetic. It passed on a native Windows runner, under Wine on Linux, and when started by `milkwin` inside a Wine environment. A minimal MSI (`milkprobe.msi`, built with `wixl` from `scripts/fixtures/milkprobe.wxs`) installed `winprobe.exe` into a Wine prefix with `msiexec /i`, the installed copy passed `milkwin run`, and `msiexec /x` removed it.
- What this shows: console PE programs and simple MSI packages work with `milkwin` on Wine 10.0; environment create/duplicate/backup/restore/delete work on the server data directory.
- What this does not show: that any real Windows application, installer or audio tool works. The MILKOS image does not ship Wine, and Wine GUI windows are not streamed to the thin client yet.
- Wine prefixes are not genuine Windows installations. No universal compatibility is claimed. Windows-only drivers, ASIO, hardware audio interfaces, kernel drivers and anti-cheat are unsupported.

## Cloud limitations found

- Freebuff has no cloud computer or cloud VM, and its site hosting cannot boot kernels.
- The available cloud implementation is GitHub: public repository, GitHub-hosted Actions runners (Ubuntu and Windows), Actions artifacts and Releases. Runners are ephemeral; artifacts expire after 90 days; Releases keep the beta files.
- No cloud IaaS account (for example a rented VM) is connected, so no persistent cloud VM exists. A search found paid VPS providers (for example Kamatera) as an option; nothing was provisioned or paid for.

## Security notes for the beta

- Local MILKOS boots as a single root user from RAM. There is no login, firewall or sandbox.
- Cloud login uses a shared token with a SHA-1 challenge-response; there is no TLS, no user account system and one shared desktop session per server.
- No MILKOS component executes downloaded files automatically. `milkwin install-exe` and `run` run a file only when a user calls them explicitly.
- The beta never writes to a physical disk unless the user explicitly attaches one to a VM or gives `--data-dir` on a server.
