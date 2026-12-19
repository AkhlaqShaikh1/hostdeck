# Tap: brew tap akhlaqshaikh1/hostdeck https://github.com/AkhlaqShaikh1/hostdeck
# Hostdeck updates itself, so the cask always installs the latest release.
cask "hostdeck" do
  version :latest
  sha256 :no_check

  url "https://github.com/AkhlaqShaikh1/hostdeck/releases/latest/download/Hostdeck_aarch64.app.tar.gz"
  name "Hostdeck"
  desc "Desktop SSH host manager backed by ~/.ssh/config"
  homepage "https://github.com/AkhlaqShaikh1/hostdeck"

  depends_on arch: :arm64

  app "Hostdeck.app"

  # The app is ad-hoc signed, not notarized. macOS kills it at launch while it is quarantined.
  postflight do
    system_command "/usr/bin/xattr", args: ["-dr", "com.apple.quarantine", "#{appdir}/Hostdeck.app"]
  end

  zap trash: "~/Library/Application Support/dev.local.hostdeck"
end
