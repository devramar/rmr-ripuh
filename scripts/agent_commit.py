#!/usr/bin/env python3
"""Commit staged changes with explicit AI attribution while preserving reviewer identity."""
from __future__ import annotations
import os
import subprocess
import sys


def git_config(key: str) -> str:
    result = subprocess.run(["git", "config", "--get", key], text=True, capture_output=True)
    if result.returncode != 0 or not result.stdout.strip():
        raise SystemExit(f"agent_commit: missing git config {key}; configure the human reviewer identity first")
    return result.stdout.strip()


def main() -> int:
    agent_name = os.environ.get("AGENT_GIT_NAME", "").strip()
    agent_email = os.environ.get("AGENT_GIT_EMAIL", "").strip()
    if not agent_name or not agent_email:
        raise SystemExit("agent_commit: AGENT_GIT_NAME and AGENT_GIT_EMAIL are required")

    reviewer_name = git_config("user.name")
    reviewer_email = git_config("user.email")
    trailer = f"Human-Reviewer: {reviewer_name} <{reviewer_email}>"

    env = os.environ.copy()
    env.update({
        "GIT_AUTHOR_NAME": agent_name,
        "GIT_AUTHOR_EMAIL": agent_email,
        "GIT_COMMITTER_NAME": agent_name,
        "GIT_COMMITTER_EMAIL": agent_email,
    })

    cmd = ["git", "commit", "--trailer", trailer, *sys.argv[1:]]
    return subprocess.run(cmd, env=env).returncode


if __name__ == "__main__":
    raise SystemExit(main())
