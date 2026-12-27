Device management
=================

Mosaic Studio connects over OpenSSH to an explicitly enabled development
image. The target must run a versioned Mosaic image with the same framework
version as Studio. Physical targets need reachable networking and an SSH
server. Production images do not include the management endpoint by default.

Enable a development target
---------------------------

Set the following in a development build's BitBake configuration or in the
product layer's image append:

.. code-block:: bitbake

   MOSAIC_DEVICE_MANAGEMENT = "1"

Build the development image using the matching Mosaic CLI or Studio release.
For a direct BitBake build, set MOSAIC_DISTRO_VERSION to that release in
the build configuration as well. The default `development` version is
intentionally rejected by the endpoint. The option installs Python, the
management helper and OpenSSH in the development image. The SSH policy permits
only public-key authentication for root and disables forwarding. Provision
a public key before connecting. Keep the private key on the host.

For example, a product layer can provide a development-only key package.
Create a recipe named mosaic-device-access.bb and put the developer's public
key in its files/authorized_keys file:

.. code-block:: bitbake

   SUMMARY = "Development SSH public keys"
   LICENSE = "CLOSED"
   SRC_URI = "file://authorized_keys"

   do_install() {
       install -d -m 0700 ${D}/root/.ssh
       install -m 0600 ${UNPACKDIR}/authorized_keys ${D}/root/.ssh/authorized_keys
   }

   FILES:${PN} += "/root/.ssh/authorized_keys"

Include the package in the development image append with
`IMAGE_INSTALL:append:mosaic-dev = " mosaic-device-access"`. Restrict the
package to the intended development image and protect exported images. On a
physical device with a trusted local console, the same public key can instead
be installed in `/root/.ssh/authorized_keys` with directory mode 0700 and file
mode 0600. Never copy a private key into an image.

Check the target console for the machine ID, version and SSH host fingerprint:

.. code-block:: sh

   cat /etc/machine-id
   cat /etc/os-release
   ssh-keygen -lf /etc/ssh/ssh_host_ecdsa_key.pub
   systemctl status sshd.socket

The host key algorithm depends on the image configuration. If the server uses
a different host key, inspect its public key instead. Verify the fingerprint
through a trusted console or another independent channel before adding the
host to the host's OpenSSH known hosts file. For a nonstandard port, use
`[host]:port` in the known hosts entry. Studio requires an existing trusted
host entry and never accepts an unknown or changed key automatically. A changed
key needs independent verification before replacing the entry. Give every
physical device a unique machine ID and SSH host key.

QEMU
----

Launch a development QEMU image with the network option enabled in Studio.
The user-mode network forwards the selected host port on loopback to the
guest's SSH port. For example, host `127.0.0.1` and port `2222` connect
to guest port 22. The default QEMU launch remains disconnected. No Docker
port publishing is needed because QEMU runs on the host.

For a manual launch from the exported image directory, use the following
command on Linux with the GTK display backend. On macOS use `cocoa` for
the display backend:

.. code-block:: sh

   qemu-system-aarch64 \
       -machine virt -cpu cortex-a57 -smp 4 -m 512 \
       -display gtk -device virtio-gpu-pci -device qemu-xhci \
       -device usb-tablet -device usb-kbd -device virtio-rng-pci \
       -nic user,model=virtio-net-pci,hostfwd=tcp:127.0.0.1:2222-:22 \
       -kernel Image -append 'root=/dev/vda rw rootwait console=ttyAMA0 console=tty0' \
       -drive id=disk0,file=./mosaic-image-dev-qemuarm64.rootfs.ext4,if=none,format=raw \
       -device virtio-blk-pci,drive=disk0 -serial mon:stdio

Use a private copy of the exported root filesystem for this command.
Persistent guest writes preserve the generated SSH host key and machine ID
across boots. Studio's snapshot launch discards guest writes when it exits,
so a newly generated host key or machine ID can change on the next launch.
Verify and provision the new identity through a trusted channel before
reconnecting. The manual command exposes the guest console for verification.
Use a private persistent copy when stable identity is needed.

Connect and operate
-------------------

In either Devices view, enter the host, port, SSH user, expected machine ID and
an optional private key path. OpenSSH can also use the host's SSH agent.
Connect after verifying the host key. Studio checks the target identity,
framework version and protocol before management operations. Disconnect stops
the associated streams. Reconnect after resolving a network, authentication or
identity error.

The inventory lists applications from the shell's installed metadata and
services explicitly registered by the product. Registered services can be
started, stopped or restarted with systemd. Application launch and switching
remain controlled by the Mosaic shell, which enforces the single active
application policy. Studio cannot remotely launch or stop a shell application.
Select it in the shell's application overview. Application output appears in
the shell journal; service output appears in the service journal. Device logs
show the system journal. Resource metrics report sampled CPU usage, available
memory and root filesystem capacity.

The remote terminal runs with the SSH user's privileges. Use the terminal
and logs for diagnosis. Studio provides no debugger, breakpoints or IDE
integration. For source-level debugging, use the matching SDK and a
product-provisioned debugging setup in an isolated development environment.
Debugger availability and symbols depend on the image and build.

Register deployable components
------------------------------

Deployment replaces one existing native ELF executable registered by the
product. An unregistered application remains visible in the inventory but
cannot be deployed. Add a root-owned JSON file to
`/etc/mosaic/device.d/<id>.json` in the development image. The filename
must match the component ID. For the example application's telemetry service:

.. code-block:: json

   {
     "id": "example-application-telemetry",
     "kind": "service",
     "version": "0.1.0",
     "path": "/usr/bin/example-application-telemetry",
     "unit": "example-application-telemetry.service"
   }

For an application, use `"kind": "application"`, its catalog ID and
executable path, and omit `unit`. Install the registration through the
product layer alongside the component. The executable must be a root-owned
regular file under `/usr/bin` or `/usr/libexec/mosaic-apps`. The
registration, executable and their parent directories must be root-owned,
without group or other write permission, and must not be symlinks. Special
permission bits are unsupported. Service units are explicitly trusted
product units. System and Mosaic session units cannot be registered.

Choose a raw executable built for the target architecture and matching
Mosaic release, and enter its component version. The helper checks the
declared framework version, SHA-256, size (up to 64 MiB), ELF type and
architecture against the installed executable. These checks do not prove ABI
or dependency compatibility. The operator is responsible for building a
compatible artifact from trusted sources. Packages, libraries, unit files,
configuration and arbitrary paths cannot be deployed. Deploying replaces
the file atomically and preserves one previous executable for rollback.
Rollback swaps the current and previous versions. Restart a service explicitly
to run its new executable. An already running application continues using its
old executable until the shell stops it and it is launched again. Changes to
the catalog metadata require rebuilding the image.

An interrupted write or full filesystem can require local recovery. Inspect
the installed executable and the root-owned state under
`/var/lib/mosaic-device` before retrying. Retain the original image or
package for recovery. This development workflow does not replace a signed
production update system. Root SSH access grants full control of the device.
Restrict network access to trusted development hosts and disable the endpoint
in production.

Protocol and verification
-------------------------

The helper accepts one JSON request on standard input and returns a JSON
object with `ok` and either `result` or `error`. The
`identity` command returns the machine ID, hostname, framework version,
protocol version and profile. All other requests include
`expected_device_id` and `expected_framework_version`. Supported
commands are `inventory`, `metrics`, `start`, `stop`,
`restart`, `deploy` and `rollback`. Component operations
include `id`. Deployment also includes `framework_version`,
`version`, `sha256` and `content_base64`. For streaming, invoke
`mosaic-device logs` or `mosaic-device terminal` and send the matching
command and identity fields as the first JSON line. The logs request can
include a component ID. Failed requests return a nonzero exit status.

Run the host simulations with:

.. code-block:: sh

   python3 -m unittest discover -s yocto/layers/meta-mosaic-product/recipes-support/mosaic-device/tests -v

For target verification, confirm the identity and SSH fingerprint, connect,
inspect the inventory and metrics, stream a service log, then exercise
start, stop and restart on a registered test service. Deploy a compatible test
executable, verify its version, roll it back and restart the service.
Verify disconnect and reconnect and open the terminal. Repeat on physical
hardware with its own host key and machine ID. Host simulations do not
establish hardware behavior or validate a built image.
