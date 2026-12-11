#!/usr/bin/env python3
"""Writes a Homebrew formula and winget manifests for a release, from its checksums.

    manifests.py VERSION OWNER/REPO SHA256SUMS OUTPUT_FOLDER

They still need submitting: the formula to a tap, and the manifests to microsoft/winget-pkgs.
"""
import os
import sys


def main(version, repo, sums_file, out):
    sums = {}
    with open(sums_file) as f:
        for line in f:
            digest, name = line.split()
            sums[name.lstrip("*")] = digest

    def asset(target, kind):
        name = f"srv-{version}-{target}.{kind}"
        if name not in sums:
            sys.exit(f"{name} isn't in {sums_file}")
        return f"https://github.com/{repo}/releases/download/v{version}/{name}", sums[name], f"srv-{version}-{target}"

    def brew_block(target):
        url, digest, folder = asset(target, "tar.gz")
        return f'      url "{url}"\n      sha256 "{digest}"\n'

    os.makedirs(out, exist_ok=True)
    with open(os.path.join(out, "srv.rb"), "w") as f:
        f.write(f'''class Srv < Formula
  desc "Publish and follow video in an open format"
  homepage "https://github.com/{repo}"
  version "{version}"
  license "MIT"

  on_macos do
    on_arm do
{brew_block("aarch64-apple-darwin")}    end
    on_intel do
{brew_block("x86_64-apple-darwin")}    end
  end
  on_linux do
    on_arm do
{brew_block("aarch64-unknown-linux-musl")}    end
    on_intel do
{brew_block("x86_64-unknown-linux-musl")}    end
  end

  depends_on "ffmpeg"

  def install
    bin.install "srv-daemon", "srv-host", "srv-watch"
  end

  test do
    assert_match version.to_s, shell_output("#{{bin}}/srv-host --version")
  end
end
''')

    url, digest, folder = asset("x86_64-pc-windows-msvc", "zip")
    package = "SatelliteDish.srv"
    common = f"PackageIdentifier: {package}\nPackageVersion: {version}\n"
    folder_out = os.path.join(out, "winget")
    os.makedirs(folder_out, exist_ok=True)
    files = {
        f"{package}.yaml": f"{common}DefaultLocale: en-US\nManifestType: version\nManifestVersion: 1.6.0\n",
        f"{package}.locale.en-US.yaml": f"{common}PackageLocale: en-US\nPublisher: SatelliteDish\nPackageName: srv\n"
        f"License: MIT\nShortDescription: Publish and follow video in an open format\n"
        f"ManifestType: defaultLocale\nManifestVersion: 1.6.0\n",
        f"{package}.installer.yaml": f"{common}InstallerType: zip\nNestedInstallerType: portable\nNestedInstallerFiles:\n"
        f"- RelativeFilePath: {folder}\\srv-host.exe\n- RelativeFilePath: {folder}\\srv-daemon.exe\n- RelativeFilePath: {folder}\\srv-watch.exe\n"
        f"Dependencies:\n  PackageDependencies:\n  - PackageIdentifier: Gyan.FFmpeg\n"
        f"Installers:\n- Architecture: x64\n  InstallerUrl: {url}\n  InstallerSha256: {digest.upper()}\n"
        f"ManifestType: installer\nManifestVersion: 1.6.0\n",
    }
    for name, content in files.items():
        with open(os.path.join(folder_out, name), "w") as f:
            f.write(content)


if __name__ == "__main__":
    if len(sys.argv) != 5:
        sys.exit(__doc__)
    main(*sys.argv[1:])
