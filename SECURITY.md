# Security Policy

## Supported versions

| Version | Supported |
|---|---|
| latest release / `main` | yes |
| older releases | no. Please upgrade |

## Reporting a vulnerability

Please **do not open a public issue**. Report privately through [GitHub Security Advisories](../../security/advisories/new), using "Report a vulnerability" on the Security tab.

Please include:

- affected version or commit, and your OS;
- steps to reproduce or a proof of concept;
- the impact you see (what an attacker gains, and which inputs they need to control).

What to expect:

| | Target |
|---|---|
| Acknowledgement | within 3 days |
| Initial assessment and severity | within 7 days |
| Fix for High/Critical | within 30 days, with a coordinated disclosure date |

You will be credited in the advisory and changelog unless you ask not to be.

## Scope

In scope, among others:

- **Config injection.** Writing attacker-controlled options into `~/.ssh/config`, for example `ProxyCommand` via form fields, pasted ssh commands or PuTTY import.
- **Command-line injection.** Argument or option injection into `ssh`, `ssh-keygen` or the shell.
- **Untrusted server data.** Server-controlled data (terminal output, OSC sequences, SFTP file names) escaping its sandbox: path traversal, opening non-http links, script execution in the webview.
- **Agent permission bypass.** Bypassing `hostdeck mcp` permissions: reaching an unshared host, running commands with Read access, touching local files outside the agent folder, or actions missing from the agent activity log.
- **Sync.** Breaking sync confidentiality or integrity.
- **Build pipeline.** Supply-chain issues in the build or release workflows.

Out of scope:

- attacks that need another process already running as the same OS user;
- issues in OpenSSH itself (report those to OpenSSH);
- things a user explicitly chose, such as granting an agent Full access or enabling session logging.

## Design notes

Hostdeck never stores passwords or private keys; OpenSSH handles all authentication. See [docs/security](docs/security/) for the threat model and review reports.
