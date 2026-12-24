#!/usr/bin/env python3
"""Builds the Microsoft Store packages dist/store/fernsay-<version>-<arm64|x64>.msix from dist/<arm64|x64>.

The Store signs them. NAME, PUBLISHER and PUBLISHER_NAME are shown in Partner Center under Product identity once the name is
reserved. With --test the package gets the mark Windows wants for an unsigned one, to install it with Add-AppxPackage -AllowUnsigned.
"""
import base64, hashlib, pathlib, re, subprocess, sys, tempfile, zipfile
from xml.sax.saxutils import quoteattr

NAME, PUBLISHER, PUBLISHER_NAME = "TVHACKS.Fernsay", "CN=00000000-0000-0000-0000-000000000000", "TVHACKS"
UNSIGNED = "CN=Fernsay test, OID.2.25.311729368913984317654407730594956997722=1"

MANIFEST = """<?xml version="1.0" encoding="utf-8"?>
<Package xmlns="http://schemas.microsoft.com/appx/manifest/foundation/windows10"
  xmlns:uap="http://schemas.microsoft.com/appx/manifest/uap/windows10"
  xmlns:desktop="http://schemas.microsoft.com/appx/manifest/desktop/windows10"
  xmlns:rescap="http://schemas.microsoft.com/appx/manifest/foundation/windows10/restrictedcapabilities"
  IgnorableNamespaces="uap desktop rescap">
  <Identity Name={name} Publisher={publisher} Version="{version}" ProcessorArchitecture="{arch}" />
  <Properties>
    <DisplayName>Fernsay</DisplayName>
    <PublisherDisplayName>{publisher_name}</PublisherDisplayName>
    <Logo>Assets\\StoreLogo.png</Logo>
  </Properties>
  <Dependencies><TargetDeviceFamily Name="Windows.Desktop" MinVersion="10.0.19041.0" MaxVersionTested="10.0.26100.0" /></Dependencies>
  <Resources><Resource Language="en-us" /></Resources>
  <Applications>
    <Application Id="Fernsay" Executable="fernsay.exe" EntryPoint="Windows.FullTrustApplication">
      <uap:VisualElements DisplayName="Fernsay" Description="Dictation that runs on your own device" BackgroundColor="transparent"
        Square150x150Logo="Assets\\Square150x150Logo.png" Square44x44Logo="Assets\\Square44x44Logo.png" />
      <Extensions>
        <desktop:Extension Category="windows.startupTask" Executable="fernsay.exe" EntryPoint="Windows.FullTrustApplication">
          <desktop:StartupTask TaskId="Fernsay" Enabled="false" DisplayName="Fernsay" />
        </desktop:Extension>
      </Extensions>
    </Application>
  </Applications>
  <Capabilities><rescap:Capability Name="runFullTrust" /><DeviceCapability Name="microphone" /></Capabilities>
</Package>
"""


def blocks(data):
    return "".join('<Block Hash="%s"/>' % base64.b64encode(hashlib.sha256(data[i:i + 65536]).digest()).decode() for i in range(0, len(data), 65536))


def build(root, arch, version, out, test=False):
    # The Store refuses a version that starts with 0 and keeps the fourth number for itself.
    major, minor, patch = map(int, version.split("."))
    files = {p.relative_to(root / "dist" / arch).as_posix(): p.read_bytes() for p in sorted((root / "dist" / arch).rglob("*")) if p.is_file()}
    with tempfile.TemporaryDirectory() as t:
        for name, size in ("StoreLogo", 50), ("Square44x44Logo", 44), ("Square150x150Logo", 150):
            png = pathlib.Path(t, name)
            subprocess.run(["rsvg-convert", "-w", str(size), "-h", str(size), "-o", png, root / "shared/icon.svg"], check=True)
            files[f"Assets/{name}.png"] = png.read_bytes()
    files["AppxManifest.xml"] = MANIFEST.format(
        name=quoteattr(NAME), publisher=quoteattr(UNSIGNED if test else PUBLISHER), publisher_name=PUBLISHER_NAME,
        version=f"{major + 1}.{minor}.{patch}.0", arch=arch).encode()
    # shortcut: files are stored without compression (66 MB instead of about 28), compress each block if the download size matters.
    # LfhSize is the size of the file's header inside the zip.
    listing = "".join('<File Name=%s Size="%d" LfhSize="%d">%s</File>' % (quoteattr(n.replace("/", "\\")), len(d), 30 + len(n), blocks(d)) for n, d in files.items())
    files["AppxBlockMap.xml"] = ('<?xml version="1.0" encoding="UTF-8" standalone="no"?><BlockMap xmlns="http://schemas.microsoft.com/appx/2010/blockmap" '
        f'HashMethod="http://www.w3.org/2001/04/xmlenc#sha256">{listing}</BlockMap>').encode()
    kinds = {"xml": "application/vnd.ms-appx.manifest+xml", "png": "image/png", "exe": "application/x-msdownload", "dll": "application/x-msdownload"}
    ends = {n.rsplit(".", 1)[1] for n in files if "." in n.rsplit("/", 1)[-1]}
    plain = [n for n in files if "." not in n.rsplit("/", 1)[-1]]
    files["[Content_Types].xml"] = ('<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">'
        + "".join(f'<Default Extension="{e}" ContentType="{kinds.get(e, "application/octet-stream")}"/>' for e in sorted(ends))
        + "".join(f'<Override PartName="/{n}" ContentType="application/octet-stream"/>' for n in plain)
        + '<Override PartName="/AppxBlockMap.xml" ContentType="application/vnd.ms-appx.blockmap+xml"/></Types>').encode()
    with zipfile.ZipFile(out, "w", zipfile.ZIP_STORED) as z:
        for n, d in files.items():
            assert re.fullmatch(r"[\w.\-/\[\]]+", n, re.A), f"{n}: this name would need escaping"
            z.writestr(zipfile.ZipInfo(n), d)
    print(out, f"{out.stat().st_size / 1e6:.0f} MB")


if __name__ == "__main__":
    root = pathlib.Path(__file__).resolve().parent.parent
    version = re.search(r'^version = "(.+)"', (root / "windows/Cargo.toml").read_text(), re.M)[1]
    test = "--test" in sys.argv
    (root / "dist/store").mkdir(exist_ok=True)
    for arch in "arm64", "x64":
        build(root, arch, version, root / "dist/store" / f"fernsay-{version}-{arch}{'-test' * test}.msix", test)
