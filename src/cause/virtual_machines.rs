//! Containers, WSL and virtual machines, most of them one large disk image.

use super::{Cause, Rule, cause, file, folder};

const DOCKER_DESKTOP: Cause = cause(
    "Docker Desktop",
    "Images, containers and volumes of Docker Desktop, where `docker system prune` removes \
     stopped containers, unused networks, dangling images and build cache for good.",
);
const DOCKER_DISK: Cause = cause(
    "Docker disk image",
    "The virtual disk holding everything Docker Desktop stores, where `docker system prune` \
     frees space inside but may not shrink the file.",
);
const DOCKER_DATA: Cause = cause(
    "Docker data",
    "Images, containers and volumes of Docker, where `docker system prune` removes stopped \
     containers, unused networks, dangling images and build cache for good.",
);
const WSL_DISK: Cause = cause(
    "WSL disk",
    "The virtual disk of a Linux distribution under WSL, which may stay large when Linux frees \
     space, and which `wsl --unregister` destroys with all its data.",
);
const PODMAN: Cause = cause(
    "Podman data",
    "Images, containers and volumes of Podman, where `podman system prune` removes unused ones \
     for good.",
);
const VIRTUALBOX: Cause = cause(
    "VirtualBox machines",
    "Virtual machines of VirtualBox, whose snapshots and disks are removed in its manager, \
     losing what they hold.",
);
const VDI: Cause = cause(
    "VirtualBox disk",
    "The disk of a VirtualBox machine, managed in the Virtual Media Manager, where removing it \
     loses its content.",
);
const VM_DISK: Cause = cause(
    "VM disk image",
    "The disk of a virtual machine, to be compacted or removed in the program that runs the \
     machine, where removal loses its content.",
);
const VMWARE: Cause = cause(
    "VMware machine",
    "A VMware virtual machine, whose snapshots and disks are managed in VMware, where removal \
     loses what they hold.",
);
const HYPER_V: Cause = cause(
    "Hyper-V machines",
    "Virtual machines and disks of Hyper-V, managed in Hyper-V Manager, where deleting \
     checkpoints or disks loses those states.",
);
const VIRTUAL_DISK: Cause = cause(
    "virtual disk image",
    "A virtual disk used by Hyper-V, WSL or another program, to be compacted or removed by the \
     program that owns it, where removal loses its content.",
);

pub(super) const RULES: &[Rule] = &[
    folder("appdata/local/docker", DOCKER_DESKTOP, "C:/Users/demo/AppData/Local/Docker"),
    folder(
        "programdata/dockerdesktop/vm-data",
        DOCKER_DESKTOP,
        "C:/ProgramData/DockerDesktop/vm-data",
    ),
    folder(
        "library/containers/com.docker.docker",
        DOCKER_DESKTOP,
        "/Users/demo/Library/Containers/com.docker.docker",
    ),
    folder(".docker/desktop/vms", DOCKER_DESKTOP, "/home/demo/.docker/desktop/vms"),
    file("docker_data.vhdx", DOCKER_DISK, "D:/disks/docker_data.vhdx"),
    // Older versions kept the data in a file that looks like any WSL disk.
    file(
        "docker/wsl/*/ext4.vhdx",
        DOCKER_DISK,
        "C:/Users/demo/AppData/Local/Docker/wsl/data/ext4.vhdx",
    ),
    file(
        "com.docker.docker/data/vms/*/data/docker.raw",
        DOCKER_DISK,
        "/Users/demo/Library/Containers/com.docker.docker/Data/vms/0/data/Docker.raw",
    ),
    folder("var/lib/docker", DOCKER_DATA, "/var/lib/docker"),
    folder(".local/share/docker", DOCKER_DATA, "/home/demo/.local/share/docker"),
    file("ext4.vhdx", WSL_DISK, "D:/wsl/ubuntu/ext4.vhdx"),
    folder(
        "appdata/local/packages/canonicalgrouplimited*/localstate",
        WSL_DISK,
        "C:/Users/demo/AppData/Local/Packages/CanonicalGroupLimited.Ubuntu_x/LocalState",
    ),
    folder(".local/share/containers", PODMAN, "/home/demo/.local/share/containers"),
    folder("var/lib/containers", PODMAN, "/var/lib/containers"),
    folder("virtualbox vms", VIRTUALBOX, "/home/demo/VirtualBox VMs"),
    file("*.vdi", VDI, "/home/demo/disks/box.vdi"),
    file("*.vmdk", VM_DISK, "/home/demo/disks/box.vmdk"),
    file("*.qcow2", VM_DISK, "/home/demo/disks/box.qcow2"),
    folder("*.vmwarevm", VMWARE, "/Users/demo/Virtual Machines.localized/box.vmwarevm"),
    file("*.vmem", VMWARE, "D:/vm/box/box.vmem"),
    folder(
        "programdata/microsoft/windows/hyper-v",
        HYPER_V,
        "C:/ProgramData/Microsoft/Windows/Hyper-V",
    ),
    folder("users/public/documents/hyper-v", HYPER_V, "C:/Users/Public/Documents/Hyper-V"),
    file("*.avhdx", HYPER_V, "D:/vm/box_1.avhdx"),
    file("*.vhdx", VIRTUAL_DISK, "D:/vm/box.vhdx"),
    file("*.vhd", VIRTUAL_DISK, "D:/vm/box.vhd"),
];

#[cfg(test)]
mod tests {
    use crate::cause::tests::check;

    #[test]
    fn container_and_machine_paths() {
        check(&[
            (
                "C:/Users/demo/AppData/Local/Docker/wsl/disk/docker_data.vhdx!",
                Some("Docker disk image"),
            ),
            ("C:/Users/demo/AppData/Local/Docker/wsl/main/ext4.vhdx!", Some("Docker disk image")),
            ("C:/Users/demo/AppData/Local/wsl/x/ext4.vhdx!", Some("WSL disk")),
            ("C:/Users/demo/AppData/Local/Docker/log", Some("Docker Desktop")),
            ("/var/lib/docker/overlay2", Some("Docker data")),
            ("/home/demo/VirtualBox VMs/box/box.VMDK!", Some("VM disk image")),
            // A folder with the name of a disk image is no disk image.
            ("/home/demo/box.vmdk", None),
            ("/home/demo/notes.vhdx.txt!", None),
            ("/var/lib", None),
            ("C:/Users/demo/AppData/Local/Packages", None),
        ]);
    }
}
