# Security Policy

confey lets a device on the local network control input on your PC, so pairing and encryption matter.

## Reporting a vulnerability

Please do not open a public issue for security problems. Use GitHub's private vulnerability reporting on this repository ("Security" tab, "Report a vulnerability").

Include the affected version, steps to reproduce, and the impact you expect.

## Design principles

- Only explicitly paired devices may send input.
- Traffic is authenticated and encrypted.
- The host listens on the local network only and never opens ports to the internet.
- Keys are generated locally on each device and are never committed to the repository.
