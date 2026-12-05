#!/bin/sh
exec python3 -c 'import sys; sys.path.insert(0, "/app/share/pixelcommander"); from pixelcommander.app import main; main()' "$@"
