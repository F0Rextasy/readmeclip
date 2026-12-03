class Readmeclip < Formula
  desc "Open-source Rust Screen Studio alternative for <= 5 MB auto-zoom README demos"
  homepage "https://github.com/F0Rextasy/readmeclip"
  version "0.3.0"
  license "MIT"

  on_macos do
    if Hardware::CPU.arm?
      url "https://github.com/F0Rextasy/readmeclip/releases/download/v#{version}/readmeclip-v#{version}-aarch64-apple-darwin.tar.gz"
      sha256 "REPLACE_WITH_SHA256_FROM_RELEASE_SHA256SUMS_AARCH64_APPLE_DARWIN"
    else
      url "https://github.com/F0Rextasy/readmeclip/releases/download/v#{version}/readmeclip-v#{version}-x86_64-apple-darwin.tar.gz"
      sha256 "REPLACE_WITH_SHA256_FROM_RELEASE_SHA256SUMS_X86_64_APPLE_DARWIN"
    end
  end

  on_linux do
    if Hardware::CPU.intel?
      url "https://github.com/F0Rextasy/readmeclip/releases/download/v#{version}/readmeclip-v#{version}-x86_64-unknown-linux-musl.tar.gz"
      sha256 "REPLACE_WITH_SHA256_FROM_RELEASE_SHA256SUMS_X86_64_UNKNOWN_LINUX_MUSL"
    end
  end

  def install
    bin.install "readmeclip"
  end

  test do
    assert_match "github-5mb", shell_output("#{bin}/readmeclip presets")
  end
end
