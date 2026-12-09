#!/usr/bin/env bash
# Prints Casks/agent-mcr.rb for lambda-house/homebrew-tap (MCR-251; the
# design is Jira MCR-251 comments 17701, 17705 and 17707). The release
# workflow runs it; nobody edits the cask in the tap by hand. From 0.2.3 on
# the disk image is signed with a Developer ID and notarized (MCR-9), so the
# cask says nothing about Gatekeeper.
#
#   cask.sh <version> <sha256 of Agent-MCR_<version>_universal.dmg>
#
# The two LaunchAgents are removed under `zap` only: Homebrew runs every
# `uninstall` directive but `signal:` on `brew upgrade` as well, and removing
# the runner there would end every hosted session at each upgrade.
set -euo pipefail

if [ $# -ne 2 ]; then
  echo "usage: $0 <version> <sha256 of the universal dmg>" >&2
  exit 2
fi
version=$1 sha=$2
if ! [[ $version =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]]; then
  echo "cask.sh: version must be MAJOR.MINOR.PATCH, got '$version'" >&2
  exit 2
fi
if ! [[ $sha =~ ^[0-9a-f]{64}$ ]]; then
  echo "cask.sh: sha256 must be 64 lowercase hex digits, got '$sha'" >&2
  exit 2
fi

cat <<EOF
cask "agent-mcr" do
  version "$version"
  sha256 "$sha"

  url "https://github.com/lambda-house/agent-mcr/releases/download/v#{version}/Agent-MCR_#{version}_universal.dmg"
  name "Agent MCR"
  desc "Host Claude Code and Codex sessions that keep running when the window closes"
  homepage "https://github.com/lambda-house/agent-mcr"

  # Previews are GitHub pre-releases, which :github_latest would skip
  livecheck do
    url :url
    regex(/^v?(\d+(?:\.\d+)+)$/i)
    strategy :github_releases do |json, regex|
      json.map do |release|
        next if release["draft"]

        match = release["tag_name"]&.match(regex)
        next if match.blank?

        match[1]
      end
    end
  end

  depends_on macos: :tahoe

  app "Agent MCR.app"

  uninstall quit: "cc.lambdahouse.agent-mcr"

  zap launchctl: [
        "cc.lambdahouse.agent-mcr.harness",
        "cc.lambdahouse.agent-mcr.runner",
      ],
      trash:     [
        "~/Library/Application Support/agent-mcr",
        "~/Library/Caches/agent-mcr",
        "~/Library/Caches/cc.lambdahouse.agent-mcr",
        "~/Library/Preferences/cc.lambdahouse.agent-mcr.plist",
        "~/Library/Saved Application State/cc.lambdahouse.agent-mcr.savedState",
        "~/Library/WebKit/cc.lambdahouse.agent-mcr",
      ]

  caveats <<~EOS
    Agent MCR is a preview. It asks before it starts its background
    processes. Uninstalling leaves them and their sessions running: first
    end your sessions and choose Remove background items in Settings >
    Harnesses > Background processes. To remove the settings and session
    history as well:
      brew uninstall --zap agent-mcr
  EOS
end
EOF
