#!/usr/bin/env bash
# =============================================================================
# NERO AI v5.1 — Idempotent Proxmox VE 8/9 Cloud-Init VM Provisioner
# Run directly on your Proxmox VE host (`pve`) after importing a Debian 13/12
# cloud image template (default TEMPLATE_ID=9000).
#
# Creates the 4 isolated NERO VMs matching `infrastructure/proxmox/topology.md`:
#   - 201: vm-control   (VLAN 20 core,   6 vCPU, 16 GB RAM, 100 GB NVMe)
#   - 202: vm-data      (VLAN 20 core,   4 vCPU, 16 GB RAM, 250 GB NVMe)
#   - 203: vm-sec       (VLAN 10 mgmt,   2 vCPU,  4 GB RAM,  64 GB NVMe)
#   - 204: sandbox-rust (VLAN 30 sandbox,6 vCPU, 16 GB RAM, 150 GB NVMe, nested KVM)
# =============================================================================
set -euo pipefail

TEMPLATE_ID="${TEMPLATE_ID:-9000}"
STORAGE="${STORAGE:-local-lvm}"
BRIDGE="${BRIDGE:-vmbr0}"
SSH_PUBKEY="${SSH_PUBKEY:-$HOME/.ssh/authorized_keys}"
CI_USER="${CI_USER:-nero}"

if ! command -v qm >/dev/null 2>&1; then
  echo "ERROR: 'qm' not found. Execute this script on a Proxmox VE host." >&2
  exit 1
fi

if ! qm status "$TEMPLATE_ID" >/dev/null 2>&1; then
  echo "ERROR: Cloud-Init template VMID $TEMPLATE_ID does not exist." >&2
  echo "Hint: Download Debian 13 cloud image and create template $TEMPLATE_ID first." >&2
  exit 1
fi

create_vm() {
  local vmid="$1" name="$2" cores="$3" mem_mb="$4" disk_gb="$5" vlan="$6" cpu_type="$7"

  if qm status "$vmid" >/dev/null 2>&1; then
    echo "[SKIP] VM $vmid ($name) already exists."
    return 0
  fi

  echo "[CREATE] Cloning template $TEMPLATE_ID -> VM $vmid ($name, ${cores}c/${mem_mb}MB/${disk_gb}G, VLAN ${vlan})..."
  qm clone "$TEMPLATE_ID" "$vmid" --name "$name" --full true --storage "$STORAGE"
  qm set "$vmid" \
    --cores "$cores" \
    --memory "$mem_mb" \
    --cpu "$cpu_type" \
    --agent enabled=1 \
    --scsihw virtio-scsi-single \
    --net0 "virtio,bridge=${BRIDGE},tag=${vlan},firewall=1" \
    --ciuser "$CI_USER" \
    --ipconfig0 "ip=dhcp" \
    --onboot 1

  if [ -f "$SSH_PUBKEY" ]; then
    qm set "$vmid" --sshkeys "$SSH_PUBKEY"
  fi

  qm resize "$vmid" scsi0 "${disk_gb}G"
  echo "[OK] VM $vmid ($name) provisioned."
}

# VLAN 20 (core)
create_vm 201 "nero-vm-control" 6 16384 100 20 "x86-64-v2-AES"
create_vm 202 "nero-vm-data"    4 16384 250 20 "x86-64-v2-AES"
# VLAN 10 (mgmt — governance/OpenBao/Forgejo)
create_vm 203 "nero-vm-sec"     2  4096  64 10 "x86-64-v2-AES"
# VLAN 30 (sandbox — host CPU passthrough enables nested KVM for Firecracker/Kata)
create_vm 204 "nero-sandbox-rust" 6 16384 150 30 "host"

echo ""
echo "All NERO AI v5.1 Proxmox VMs ready. Start them with:"
echo "  for id in 201 202 203 204; do qm start \$id; done"
