# nr-qwhh.30: a change to release.yml has no ordinary way to run before a tag

## What happened
The bead changed how `release.yml` builds (profile-guided, two builds and a training run on four
targets). The workflow triggers only on a version tag, so the pull request's CI never ran any of
it, and a failure would have surfaced while cutting a release. The review raised it. A temporary
workflow copying the `build` job, triggered on the bead's branch with `contents: read` and no
release or publish job, ran all four targets (20-35 minutes each) and was removed before merging.

## Why
`release.yml` has no trigger that builds without publishing.

## Cost
About 40 minutes of waiting, and one review finding that could not be answered by reading.

## Prevent by
A `pull_request` (path-filtered to `release.yml` and `scripts/build_pgo.py`) or
`workflow_dispatch` trigger on the build job, with the release and publish jobs limited to tags.

## Seen before
Release-only breakage: nr-9dm1 and nr-x4a7, both found at tag time.
