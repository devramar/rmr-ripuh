# Developer Workstation

ARCH_NODE:Developer Workstation

Owns local server profiles, deployment private keys, optional administrator username/key-path references, user interaction and SSH transport. Bootstrap starts with existing SSH access; typed admin requests delegate to the server. An explicit SSH shortcut opens a normal administrator shell. Routine uploads never use admin credentials.

ARCH_REFERENCE:Host Bootstrap

Transfers a compatible distribution and invokes the native installer; publishes the profile after restricted SFTP verification.

ARCH_REFERENCE:Privileged Boundary

Uses ordinary administrator SSH and host elevation for typed operations, never stored passwords.

ARCH_REFERENCE:Deployment Identities

Generates private keys locally and authorises only public halves.

ARCH_REFERENCE:Automatic Ingress

Publishes canonical payload, checksum and ready marker in that order.

ARCH_REFERENCE:Application Management

Delegates service configuration and lifecycle to server commands.

ARCH_REFERENCE:Edge Delivery

Delegates routing and provider administration to the host using typed administrator requests.
