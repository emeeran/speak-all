---
description: Restart Speak All (daemon + app) and re-register its shortcuts
allowed-tools: Bash(scripts/restart.sh:*)
---

Run `scripts/restart.sh $ARGUMENTS` from the repository root and report its output briefly:
the version, whether the daemon and app are running, and the active shortcuts. If anything
is "NOT running", check `~/.cache/speak-all/daemon.log` and say what went wrong.
