#!/bin/sh
# Packs the Forge3D extension and installs it into VS Code. Extra arguments go to `code`.
set -e
here=$(cd "$(dirname "$0")" && pwd)
out=$(mktemp -d)
trap 'rm -rf "$out"' EXIT
python3 - "$here/forge3d" "$out/forge3d.vsix" <<'PY'
import json, os, sys, zipfile
src, out = sys.argv[1:]
p = json.load(open(os.path.join(src, "package.json")))
manifest = f'''<?xml version="1.0" encoding="utf-8"?>
<PackageManifest Version="2.0.0" xmlns="http://schemas.microsoft.com/developer/vsx-schema/2011">
<Metadata><Identity Language="en-US" Id="{p["name"]}" Version="{p["version"]}" Publisher="{p["publisher"]}"/>
<DisplayName>{p["displayName"]}</DisplayName><Description>{p["description"]}</Description>
<Properties><Property Id="Microsoft.VisualStudio.Code.Engine" Value="{p["engines"]["vscode"]}"/></Properties></Metadata>
<Installation><InstallationTarget Id="Microsoft.VisualStudio.Code"/></Installation><Dependencies/>
<Assets><Asset Type="Microsoft.VisualStudio.Code.Manifest" Path="extension/package.json" Addressable="true"/></Assets>
</PackageManifest>'''
types = '''<?xml version="1.0" encoding="utf-8"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="json" ContentType="application/json"/><Default Extension="js" ContentType="application/javascript"/><Default Extension="vsixmanifest" ContentType="text/xml"/></Types>'''
with zipfile.ZipFile(out, "w", zipfile.ZIP_DEFLATED) as z:
    z.writestr("extension.vsixmanifest", manifest)
    z.writestr("[Content_Types].xml", types)
    for d, _, files in os.walk(src):
        for f in files:
            full = os.path.join(d, f)
            z.write(full, "extension/" + os.path.relpath(full, src))
PY
code --install-extension "$out/forge3d.vsix" --force "$@"
