# MILKOS Cloud (beta 0.2.0-cloud-alpha)

MILKOS Cloud moves the desktop, storage and Windows-compatibility workloads to a remote Linux server. The computer that sits in front of you boots a small diskless client from the MILKOS image and acts as a display and input terminal. Everything else runs on the server.

```
+-------------------------+        TCP, MILKCLOUD protocol         +----------------------------------------+
| MILKOS boot client VM   |  <---------------------------------->  | Cloud Linux server (milkserv)          |
| kernel + initramfs only |  RLE desktop frames, input events,    | milkdesk in a memory framebuffer       |
| milkclient -> /dev/fb0  |  SHA-1 challenge-response token auth  | MILKDRIVE + MilkFS data in --data-dir  |
| keyboard/mouse -> frames|                                       | milkwin Wine environments on the host  |
+-------------------------+                                        +----------------------------------------+
```

## Components

| Component | Crate | What it does |
|---|---|---|
| `milkserv` | `crates/milkserver` | Headless server: runs the MILKOS desktop (`milkdesk` library) in a memory framebuffer, authenticates clients, sends frame updates, applies remote key and mouse input, keeps the session in memory for reconnect. |
| `milkclient` | `crates/milkclient` | Diskless thin client: connects to `milkserv`, draws received frames to `/dev/fb0`, forwards `/dev/input/event*` keys and mouse, draws a local offline screen, retries with backoff, resumes the saved session id. No local disk is used. |
| `milkcloud` | `crates/milkcloud` | Shared protocol library: message framing, RLE frame codec, SHA-1 challenge-response digest, constants. |
| `milkwin` | `crates/milkwin` | Server-side Wine environment manager: create, list, info, duplicate, delete, backup, restore environments; run EXE, install MSI with `msiexec`, uninstall MSI, list apps. |
| Cloud boot mode | `crates/milkos-init`, `scripts/build-image.sh` | `milkos.mode=client` boot: loads virtio-net, configures the network with BusyBox (`ip` or `udhcpc`), starts `/bin/milkclient`. The ISO has a GRUB entry "Start MILKOS Cloud Client (connect to cloud desktop)". |

## Storage model

- The server keeps all persistent data in `--data-dir`: `drives/system.milkdrive` (16 MiB MILKDRIVE labeled `MILKCLOUD`, with `etc/motd`, `docs/cloud.txt`, `welcome.txt`, `big.txt`), `winenvs/`, `backups/`, `downloads/`, `logs/`.
- The boot client has no disk drive at all in the cloud test (QEMU runs it with `-kernel` and `-initrd` and no `-drive`). It keeps only a small session-id file at `/tmp/milkclient.session` (RAM) so it can try to resume after a network drop.
- The server sets `MILKOS_DISK` and `MILKOS_MILKDRIVE_DIR` so the same `milkdesk` code uses the cloud data directory instead of a VM disk.

## Starting the server

On a Linux x86_64 host (for example a rented cloud VM):

```
./milkserv --listen 0.0.0.0:7420 --data-dir /var/lib/milkos --token 'choose-a-long-secret' --width 1280 --height 800
```

- If `--token` is omitted, `milkserv` generates a random token and prints it as `MILKSERV-TOKEN-GENERATED`.
- Startup log lines: `MILKSERV-START`, `MILKSERV-DATA`, `MILKSERV-DESKTOP`, `MILKSERV-LISTEN <addr> session=<id> auth=challenge-sha1`, `MILKSERV-FRAME`, `MILKSERV-CLIENT auth=ok ... resumed=<true|false>`, `MILKSERV-CLIENT-DISCONNECT`.
- The server process is the only long-running part. It needs one open TCP port for clients and enough disk space in `--data-dir` for Wine environments and backups.

## Starting the client

The ISO starts in the local desktop by default. Choose **Start MILKOS Cloud Client (connect to cloud desktop)** in the GRUB menu, or boot the kernel directly:

```
qemu-system-x86_64 -accel tcg -m 512M -display none -no-reboot \
  -kernel vmlinuz-virt -initrd initramfs.cpio.gz \
  -append "console=ttyS0 rdinit=/init milkos.mode=client milkos.server=10.0.2.2:7420 milkos.token=choose-a-long-secret milkos.name=desk1 milkos.ip=10.0.2.15 milkos.gw=10.0.2.2 loglevel=3" \
  -vga none -device bochs-display -netdev user,id=n0 -device virtio-net-pci,netdev=n0
```

Client boot parameters:

| Parameter | Meaning |
|---|---|
| `milkos.mode=client` | Boot the thin client instead of the local desktop. |
| `milkos.server=<ip>:<port>` | Cloud server address. |
| `milkos.token=<token>` | Shared secret for the SHA-1 challenge-response login. |
| `milkos.name=<name>` | Client name shown in server logs. |
| `milkos.ip`, `milkos.prefix`, `milkos.gw` | Static IPv4 address, prefix length (default 24) and gateway. Defaults: `10.0.2.15`, `24`, `10.0.2.2` (QEMU user networking). |
| `milkos.dhcp=1` | Use `udhcpc` instead of a static address. |

`milkclient` also accepts `--server`, `--token`, `--name`, `--state-file`, `--config`, and the environment variables `MILKOS_SERVER` and `MILKOS_CLOUD_TOKEN`. If `/etc/milkos/client.conf` exists (`server=`, `token=`, `name=`), it is read at startup. The image build can write that file from `MILKOS_SERVER`, `MILKOS_TOKEN` and `MILKOS_CLIENT_NAME`.

When the server cannot be reached, the client draws a local offline screen (`NO CLOUD CONNECTION`, server address, reason) directly on `/dev/fb0` and retries with increasing delay. The client cannot run the MILKOS desktop without the server. After a disconnect it reconnects and asks the server to resume the saved session id (the session lives in server memory until the server restarts).

## Remote input

`milkclient` reads `/dev/input/event*` and sends key press/release, relative mouse motion and left mouse button events in `MILKCLOUD` messages. `milkserv` injects them into the cloud desktop (`inject_key`, `inject_mouse_move`, `inject_mouse_button`). Desktop shortcuts F1-F5, the mouse cursor and typing in the Terminal work the same way as on the local desktop.

## Wine environments (milkwin)

`milkwin` manages independent Wine prefixes ("virtual C:" environments) inside the server data directory. Wine prefixes are not genuine Windows installations.

```
milkwin --root /var/lib/milkos info
milkwin --root /var/lib/milkos env-create alpha --mb 2048
milkwin --root /var/lib/milkos env-list
milkwin --root /var/lib/milkos env-duplicate alpha beta
milkwin --root /var/lib/milkos env-info alpha
milkwin --root /var/lib/milkos install-exe alpha /path/to/app-setup.exe   # runs the EXE explicitly; never automatic
milkwin --root /var/lib/milkos install-msi alpha /path/to/app.msi
milkwin --root /var/lib/milkos apps alpha
milkwin --root /var/lib/milkos run alpha '/path/in/prefix/drive_c/Program Files/App/app.exe'
milkwin --root /var/lib/milkos uninstall-msi alpha /path/to/app.msi
milkwin --root /var/lib/milkos env-backup alpha
milkwin --root /var/lib/milkos env-restore winenv-alpha-<timestamp> gamma
milkwin --root /var/lib/milkos env-delete beta --yes
```

`--root` defaults to the current directory (`downloads/`, `winenvs/`, `backups/`). Wine is found from `MILKWIN_WINE`, or `wine64`/`wine` on `PATH`. MSI install and uninstall call `msiexec /i|/x Z:\path\to\file.msi /qn` inside the environment's `WINEPREFIX`. Downloaded files are only run when a user explicitly calls `install-exe` or `run`.

## Verified in cloud CI

GitHub Actions run `51222862106` (commit `e255e5c`) passed all jobs, including the MILKOS Cloud server and diskless client VM test and the milkwin Wine environment test on Ubuntu 24.04 with Wine 10.0. Evidence is in the run artifacts `milkos-vm-logs`, `milkos-wine-compat` and `milkos-screenshots`.

- Server `milkserv` 0.2.0 started on the runner with `--data-dir out/cloud-data`, created `drives/system.milkdrive`, printed `MILKSERV-LISTEN ... auth=challenge-sha1`.
- Diskless client VM booted the MILKOS kernel and initramfs with no disk drive, configured eth0 `10.0.2.15/24` gw `10.0.2.2`, connected to the server at `10.0.2.2:<port>` and rendered frames to its local framebuffer: `MILKCLIENT-CONNECTED ... resumed=false size=1280x800`, `MILKCLIENT-FRAME n=1 size=1280x800`.
- Remote keys from the QEMU monitor reached the server: F2 logged `MILKDESK-OPEN FILES`, F3 logged `MILKDESK-OPEN TERMINAL`. Typing `v`, `e`, `r`, Enter in the cloud Terminal showed `MILK> ver` and `MILKOS 0.1.0 - LINUX 7.3.10-0-VIRT-X86_64` in the client screenshot.
- The client screenshot showed the cloud desktop and the cloud MILKDRIVE labeled `MILKCLOUD` (16 MB) inside the Files app.
- A second client VM booted with no server listening drew the offline screen (`MILKCLIENT-OFFLINE-SCREEN`, `MILKCLIENT-RETRY`) and the screenshot showed `NO CLOUD CONNECTION` with the reason.
- Host-side `milkdrive fsck out/cloud-data/drives/system.milkdrive`: `fsck: ok=true files=5 dirs=3 used_blocks=19 free_blocks=4077 errors=0`.
- `cargo test --workspace` includes `crates/milkserver/tests/cloud_session.rs`: bad token rejected, authenticated frame delivery, F3 opens Terminal, reconnect resumes the session (`resumed=true`), F4 opens Calculator, Ping/Pong, cloud drive fsck.
- `milkwin` on Wine 10.0: `env-create alpha --mb 2048`, `env-duplicate alpha beta`, `install-exe alpha winprobe.exe` (`WINPROBE-PASS`), MSI built with `wixl` (`milkprobe.msi`), `install-msi alpha milkprobe.msi` (`msiexec /i` exit 0), `apps alpha` listed `Program Files/MilkProbe/winprobe.exe`, `run alpha` on the installed file (`WINPROBE-PASS`), `uninstall-msi` removed the installed file, `env-backup` and `env-restore` produced `gamma`, `env-delete beta` failed without `--yes` and succeeded with `--yes`, end marker `MILKWIN-TEST-PASS`.

## Limits and not built yet

- **Hosting:** Freebuff does not provide an always-on cloud computer or VM. GitHub Actions runners are temporary and stop after the job, so they can test the cloud architecture but cannot host `milkserv` for you. To use MILKOS Cloud every day, you need a cloud VM from a provider of your choice (any Linux x86_64 VM with a public TCP port and enough disk for Wine environments). No such VM is provisioned by this project.
- **Transport security:** login uses a SHA-1 challenge-response over TCP, not TLS. Frames and keystrokes are not encrypted in transit in this alpha. Run `milkserv` on a trusted network or behind an encrypted tunnel until TLS is added.
- **Session state:** reconnect resume exists only in server memory. A server restart loses the session; data in `--data-dir` stays on the server disk. There is one shared token, no user accounts and no per-user storage isolation.
- **Audio and MIDI:** remote audio streaming and MIDI forwarding are not built. The client sends no sound.
- **Windows apps:** `milkwin` runs console Wine programs in CI. Wine GUI apps are not yet streamed to the thin client, and the MILKOS image does not contain Wine, DXVK, VKD3D-Proton or Proton. ASIO, hardware drivers, kernel drivers and anti-cheat are unsupported.
- **Quotas:** environment allocation (`--mb`) is stored metadata and reported by `env-info`; it is not a hard quota in this beta.
- **Client:** no local apps, no local storage, no local fallback desktop. The offline screen only reports the error and retries. Only static networking inside QEMU has been tested in CI; `milkos.dhcp=1` is implemented with `udhcpc` but not covered by CI. No Wi-Fi, Bluetooth or USB support.
- **Graphical installer / double-click EXE association / Start menu shortcuts for Wine apps / GUI milkwin manager:** not built.
- **Dual boot installer:** not built; Windows partitions are never touched.
