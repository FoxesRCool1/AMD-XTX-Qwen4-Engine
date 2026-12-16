"""Read inline and shared session state, verifying each immutable object."""

import hashlib
import json


def saved(path, digest):
    def read(key):
        if (
            not isinstance(key, str)
            or len(key) != 64
            or any(c not in "0123456789abcdef" for c in key)
        ):
            raise ValueError("invalid state key")
        data = (path.parent / "objects" / key).read_bytes()
        if hashlib.sha256(data).hexdigest() != key:
            raise ValueError("state hash mismatch")
        return json.loads(data)

    result = read(digest)
    lists = {"messages", "tests"}
    fields = {"base", "tree", "book", "task", "context", "cache", "omitted", "attachments"}
    for field, key in result.pop("parts", {}).items():
        if field in result or field not in fields | lists:
            raise ValueError("unexpected shared field")
        value = read(key)
        if field in lists:
            values = []
            while True:
                if not isinstance(value, list) or len(value) != 2:
                    raise ValueError("invalid list link")
                previous, item = value
                values.append(item)
                if previous is None:
                    break
                value = read(previous)
            value = values[::-1]
        result[field] = value
    return result
