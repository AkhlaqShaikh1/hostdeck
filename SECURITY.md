# Security Policy

Hostdeck edits `~/.ssh/config` and launches `ssh`. Please report vulnerabilities privately through [GitHub Security Advisories](../../security/advisories/new), not in public issues.

Examples of what's in scope:

- Writing attacker-controlled options into the SSH config, such as `ProxyCommand` injection through form fields.
- Argument injection into the `ssh` command line.
- Loading remote scripts or content into the webview.
- Bypassing AI agent permissions in `hostdeck mcp`. Examples: reaching an unshared host, running commands on a Read host, or actions missing from `agent-log.jsonl`.

Hostdeck never stores passwords or private keys. Authentication is handled entirely by OpenSSH.
