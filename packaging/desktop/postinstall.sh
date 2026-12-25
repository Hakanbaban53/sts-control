#!/bin/sh
# The rule for the board's USB cable counts at once, not only after a restart. In a container there is no udev.
if command -v udevadm >/dev/null 2>&1 && [ -d /run/udev ]; then
  udevadm control --reload-rules || true
  udevadm trigger --subsystem-match=tty || true
fi
