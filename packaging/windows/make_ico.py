"""Convert the app PNG icon into a multi-size Windows .ico (needs Pillow)."""
import sys

from PIL import Image

Image.open(sys.argv[1]).save(sys.argv[2], sizes=[(16, 16), (24, 24), (32, 32), (48, 48), (64, 64), (128, 128), (256, 256)])
