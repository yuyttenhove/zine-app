# Zine application icon

Original vector artwork for this project, under the project's MIT license. The SVG is the source; PNGs are committed build inputs so packaging needs only Python's standard library. The icon uses the app's dark blue accent and an open photo zine.

To regenerate with ImageMagick, render `zine.svg` at 128, 256, 512, and 1024 pixels. The 1024-pixel output is `zine.png`. The packager constructs macOS ICNS and Windows ICO containers from these PNGs without external image libraries.
