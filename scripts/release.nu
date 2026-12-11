#!/usr/bin/env nu

# Tag HEAD of main with the next v<N> version and push the tag to origin.
def main [
  --dry-run # Print the tag and commit without creating or pushing the tag
] {
  git fetch --quiet --tags origin

  let branch = git rev-parse --abbrev-ref HEAD | str trim
  if $branch != "main" {
    error make --unspanned { msg: $"releases are cut from main, but the current branch is ($branch)" }
  }

  if (git status --porcelain | str trim | is-not-empty) {
    error make --unspanned { msg: "the working tree is not clean" }
  }

  let commit = git rev-parse HEAD | str trim
  if $commit != (git rev-parse origin/main | str trim) {
    error make --unspanned { msg: "main is not up to date with origin/main" }
  }

  let latest = git tag --list "v*"
    | lines
    | where $it =~ '^v\d+$'
    | each { str substring 1.. | into int }
    | append 0
    | math max
  let tag = $"v($latest + 1)"

  print $"Tagging ($commit) as ($tag)"
  if $dry_run {
    return
  }

  git tag $tag $commit
  git push origin $tag
}
