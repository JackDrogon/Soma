"""Validate a frozen script before replacing its one authorized sync block."""

import hashlib


def replace_sync_block(source, name, expected_sha256, original, adapted):
    if adapted in source:
        raise ValueError(f"{name} is already adapted")
    occurrences = source.count(original)
    if occurrences != 1:
        shape = "duplicate" if occurrences > 1 else "unexpected"
        raise ValueError(
            f"{shape} {name} synchronization block: found {occurrences}"
        )
    digest = hashlib.sha256(source).hexdigest()
    if digest != expected_sha256:
        raise ValueError(
            f"unexpected {name} source hash: expected {expected_sha256}, found {digest}"
        )
    return source.replace(original, adapted)
