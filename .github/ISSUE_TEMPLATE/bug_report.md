---
name: Bug report
about: Report a startup failure, wrong output or a regression
---

## What happened?

Describe what you expected and what you saw. Include a short reproduction with
the command, flags, model revision, and a public example prompt and seed if relevant.
Remove private prompts, paths and credentials from logs.

## Environment

- Server version and commit from `amd-engine-server --version`
- GPU model, Linux distribution and kernel
- Vulkan driver and Mesa version from the server load log
- Shader compiler version from the load log or `glslangValidator --version` on the build host

## Speculative decoding

If output changes with speculation, include the first mismatch from
`bash tools/check-spec.sh` if you can run it on a free card.
After a GPU hang or reset, stop testing and include the relevant kernel log instead.
