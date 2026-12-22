# MILKOS beta 0.1.0 - user manual

## Starting MILKOS

MILKOS boots from the ISO or from `vmlinuz-virt` + `initramfs.cpio.gz` in a virtual machine (see `docs/INSTALL.md`). The root filesystem is in RAM, so every change is lost after a power-off.

## Desktop controls

| Input | Action |
|---|---|
| F1 | Open/close the start menu |
| F2 | Open Files |
| F3 | Open Terminal |
| F4 | Open Calculator |
| F5 | Open System Monitor |
| ESC | Close the start menu |
| Mouse click | Start button (bottom-left), desktop icons, start menu entries, taskbar buttons, window buttons, app controls |
| Drag title bar | Move a window; release at the top edge to maximize, at the left/right edge to snap to half screen |
| Double-click title bar | Maximize/restore |

Desktop icons: FILES, TERMINAL, MILKDRIVE, SETTINGS. The taskbar shows the Start button, one button per open window and the clock and date (the time is UTC).

## Start menu apps

- **Files** - shows the MILKDRIVE and MilkFS on `/dev/vda`: drive label, size, free blocks, fsck result, root entries with sizes. Click an entry to select it; text files show a preview. Read-only in this beta.
- **Terminal** - commands: `help`, `ver`, `ls`, `cat <path>`, `drives`, `df`, `date`, `clear`, `echo <text>`. `drives` reads `/dev/vda`.
- **Calculator** - integer `+ - * /`, `C` or the on-screen C button clears, `=` or Enter evaluates. Use the on-screen buttons or the keyboard (top-row digits, numpad digits, `+ - * /`, Enter, `c`).
- **Text Editor** - type text; Ctrl+S or F9 saves to `/tmp/milk-note.txt` (RAM); F10 reloads that file.
- **Settings** - three wallpaper themes (click a swatch); shows system information from `/proc`.
- **System Monitor** - kernel release, uptime, load average, process count, memory from `/proc`; updates once per second while visible.
- **MilkDrive** - lists `/var/milkdrive/*.milkdrive`; **NEW DRIVE 4 MIB** creates a new MILKDRIVE image formatted with MilkFS in RAM; **REFRESH LIST** rescans.
- **MilkFS** - **RUN FSCK** checks the MilkFS inside `/dev/vda`; **WRITE /UI-NOTE.TXT** writes a note to MilkFS on `/dev/vda` and writes the image back to the disk.
- **Torrent** - shows the demo torrent (`/etc/milkos/demo.torrent`), verifies it against `/etc/motd` and shows `PIECES VERIFIED` or `VERIFY FAILED`; click the status badge to verify again.
- **Clock** - UTC time, date and month calendar.

## Text shell

Boot with `milkos.mode=shell` or choose the text shell entry in GRUB. Commands:

`help ver ls cat echo write mkdir rm df mem drives lsfs catfs fsckfs torrent date motd clear poweroff reboot`

Examples:

```
drives
fsckfs /dev/vda
lsfs /dev/vda /
catfs /dev/vda /etc/motd
torrent /etc/motd
poweroff
```

## Boot self-test

`milkos.mode=test` runs the automated check: kernel and memory info, MILKDRIVE header, MilkFS fsck/read/write, torrent verification, `/proc` check. It prints `MILKOS-TEST-PASS` and powers off.

## Limits in this beta

- RAM-only root: files in `/tmp` and `/var` are lost on power-off.
- Single root user; no login, permissions, networking or audio.
- Files app is read-only; there is no copy/move/delete UI yet.
- No Wine, no EXE/MSI runner, no Windows C: environments.
- No disk installer.
