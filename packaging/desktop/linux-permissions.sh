#!/bin/sh
# Installs the udev rule for connecting to the board without being an administrator. Run once: sudo ./linux-permissions.sh
set -e
cp "$(dirname "$0")/60-sts17.rules" /etc/udev/rules.d/
udevadm control --reload-rules
udevadm trigger --subsystem-match=tty
echo "Done. Unplug the cable and plug it in again."
