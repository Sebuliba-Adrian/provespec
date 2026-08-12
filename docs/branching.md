# Branching and releases

ProveSpec uses a lightweight protected-branch workflow:

- `main` is always releasable and receives reviewed pull requests.
- `develop` is the optional integration branch for changes that need to
  land together before promotion to `main`.
- `agent/*` branches hold isolated implementation work and open pull
  requests into `main` or `develop`.
- `release/*` branches are only for final release stabilization.
- tags named `vX.Y.Z` trigger signed, checksummed binary publication.

Direct feature commits to `main` should be avoided. CI must pass formatting,
Clippy, tests, evals, packaging, coverage generation, and end-to-end smoke
tests before merge.
