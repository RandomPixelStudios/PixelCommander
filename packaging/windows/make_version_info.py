"""Write a PyInstaller version resource (file properties: product name, version, publisher) for PixelCommander.exe.

usage: python make_version_info.py <version> <out.txt>
"""
import sys

version, out = sys.argv[1], sys.argv[2]
nums = [int(x) for x in version.split(".")[:4]]
nums += [0] * (4 - len(nums))
t = tuple(nums)
fields = {
    "CompanyName": "Random Pixel Studios",
    "FileDescription": "PixelCommander",
    "FileVersion": version,
    "InternalName": "PixelCommander",
    "LegalCopyright": "Copyright (c) 2026 Random Pixel Studios. MIT License.",
    "OriginalFilename": "PixelCommander.exe",
    "ProductName": "PixelCommander",
    "ProductVersion": version,
}
strings = ",\n          ".join("StringStruct(%r, %r)" % kv for kv in fields.items())
open(out, "w", encoding="utf-8").write(f"""VSVersionInfo(
  ffi=FixedFileInfo(filevers={t}, prodvers={t}, mask=0x3f, flags=0x0, OS=0x40004, fileType=0x1, subtype=0x0,
                    date=(0, 0)),
  kids=[
    StringFileInfo([StringTable('040904B0', [
          {strings}])]),
    VarFileInfo([VarStruct('Translation', [1033, 1200])])
  ]
)
""")
print("wrote", out)
