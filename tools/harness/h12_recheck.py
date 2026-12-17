"""Repeat only the arms that can call the local snapshot editor after a fix."""

import os

import h12_matrix as matrix


def local_arms():
    # Keep both budgets, both transports, every selected task and the original
    # native order. The plan records the full job list before any generation.
    matrix.ARMS["http"] = ["C"]


if __name__ == "__main__":
    os.umask(0o077)
    local_arms()
    matrix.main()
