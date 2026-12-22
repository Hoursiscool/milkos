#!/usr/bin/env bash
# Boot the MILKOS ISO in QEMU (BIOS and UEFI) and check that GRUB, kernel and init start.
set -euo pipefail
OUT="$(cd "${1:?usage: iso_qemu_test.sh <out_dir>}" && pwd)"
ISO="$OUT/milkos-beta.iso"
LOG="$OUT/logs"
mkdir -p "$LOG"
if [ ! -f "$ISO" ]; then echo "missing $ISO"; exit 1; fi

boot_test() {
  local name="$1"; shift
  local log="$LOG/iso-$name.log"
  rm -f "$log"
  qemu-system-x86_64 -accel tcg -m 512M -no-reboot -display none -cdrom "$ISO" -boot d \
    -serial "file:$log" "$@" >/dev/null 2>&1 &
  local pid=$!
  local ok=0
  for _ in $(seq 1 150); do
    # The default GRUB entry starts the desktop (MILKDESK-START) when a framebuffer
    # exists, or falls back to the text shell (MILKOS shell 0.1.0).
    if grep -qE "MILKOS shell 0.1.0|MILKDESK-START" "$log" 2>/dev/null; then ok=1; break; fi
    if ! kill -0 "$pid" 2>/dev/null; then break; fi
    sleep 1
  done
  kill "$pid" 2>/dev/null || true
  wait "$pid" 2>/dev/null || true
  if [ "$ok" != "1" ]; then
    echo "ISO-${name}-TEST-FAIL: GRUB/kernel/init did not reach the MILKOS userland"
    tail -80 "$log" 2>/dev/null || true
    return 1
  fi
  if grep -q "Kernel panic" "$log"; then echo "ISO-${name}-TEST-FAIL: kernel panic"; return 1; fi
  if ! grep -q "\[init\]" "$log"; then echo "ISO-${name}-TEST-FAIL: no init log"; return 1; fi
  echo "ISO-${name}-TEST-PASS (GRUB -> kernel -> init -> userland)"
}

boot_test bios

CODE=""
VARS=""
if [ -f /usr/share/ovmf/OVMF.fd ]; then
  boot_test uefi -bios /usr/share/ovmf/OVMF.fd
elif [ -f /usr/share/OVMF/OVMF.fd ]; then
  boot_test uefi -bios /usr/share/OVMF/OVMF.fd
else
  for c in /usr/share/OVMF/OVMF_CODE_4M.fd /usr/share/ovmf/OVMF_CODE_4M.fd /usr/share/OVMF/OVMF_CODE.fd /usr/share/ovmf/OVMF_CODE.fd; do
    [ -f "$c" ] && CODE="$c" && break
  done
  for v in /usr/share/OVMF/OVMF_VARS_4M.fd /usr/share/ovmf/OVMF_VARS_4M.fd /usr/share/OVMF/OVMF_VARS.fd /usr/share/ovmf/OVMF_VARS.fd; do
    [ -f "$v" ] && VARS="$v" && break
  done
  if [ -n "$CODE" ] && [ -n "$VARS" ]; then
    cp "$VARS" "$LOG/ovmf-vars.fd"
    boot_test uefi -drive "if=pflash,format=raw,readonly=on,file=$CODE" -drive "if=pflash,format=raw,file=$LOG/ovmf-vars.fd"
  else
    echo "OVMF firmware not found: skipping UEFI ISO test"
  fi
fi
