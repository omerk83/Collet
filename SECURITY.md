# Security

Only the newest release gets fixes.

Report a security problem privately, with **Report a vulnerability** on the repository's
Security tab, not in a public issue. Say which version you use (the window title shows it) and
how to reproduce the problem.

Things worth knowing:

- API keys are kept in the operating system's keychain, never in project files or logs.
- Feature scripts run in a sandbox with no files, network, clock or randomness.
- Plugins are separate programs with your own user's rights. Install only ones you trust.
