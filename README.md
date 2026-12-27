# Zine

Zine is a local, native photo-zine editor for turning photographs, graphics and text into finished publications. It runs as a desktop application with no browser, webview, account or cloud service: projects, media and print exports stay on your computer.

![Zine editing workspace](assets/readme/workspace.png)

## Overview

Zine covers the whole small-publication workflow:

- **Document setup** — page size, orientation, facing spreads or single pages, margins, bleed and page background.
- **Media library** — import JPEG, PNG, SVG and supported font files, organize them in folders, and reuse them across pages. Originals are copied into the project, so moving a project does not break its media.
- **Page composition** — drag and drop images, crop and transform them independently, draw text boxes and vector shapes, align and group elements, snap to page edges, centers and measured gaps, and reorder pages or spreads by dragging them in the Pages panel.
- **Typography** — shaped Unicode text, bidi and right-to-left support, rich character ranges, linked text frames that continue across pages, system-font discovery and portable imported fonts. Fonts currently used, imported and installed are grouped separately in the font selector.
- **Pages panel** — navigate the document, reorder pages or interior spreads, and see the active page revealed automatically.
- **Save and recover** — explicit saves, optional background auto-save, undo/redo, project copying and recovery after an interrupted session.
- **Print export** — RGB review PDFs, CMYK output with ICC profiles and PDF/X-4 output with built-in checks. Text stays selectable, vectors stay sharp and images are embedded from the original files.

## Installation

### Download a release

Prebuilt installers are published on the [GitHub Releases page](https://github.com/yuyttenhove/zine-app/releases) when available:

- **Linux:** download the `.AppImage`, make it executable (`chmod +x Zine-*.AppImage`) and run it. On systems without FUSE, use `--appimage-extract-and-run`.
- **Windows:** download and run the `.msi` installer.
- **macOS:** download the `.dmg`, open it and copy **Zine** to Applications. macOS 13 or newer is required.

Release builds are currently unsigned. Windows SmartScreen or macOS Gatekeeper may show a warning; only download releases from the project’s GitHub page.

### Build from source

You need a current stable Rust toolchain and a C compiler. On Linux, install the native build dependencies first (Ubuntu/Debian example):

```sh
sudo apt-get install build-essential pkg-config patchelf \
  libx11-dev libxkbcommon-dev libwayland-dev \
  libgl1-mesa-dev libegl1-mesa-dev libdbus-1-dev
```

Then build and run:

```sh
git clone https://github.com/yuyttenhove/zine-app.git
cd zine-app
cargo build --release --locked
./target/release/zine
```

You can also launch directly with `cargo run --locked`.

To open a project directly:

```sh
zine --project "/path/to/My Zine.zine"
```

## Getting started

1. Choose the publication format in **Setup** and select **Start designing**.
2. Import photographs, SVG graphics or fonts in **Media**, or drop files onto the window. Importing into an unnamed project asks where to save the project first.
3. Drag media onto a page, or double-click an item in the filmstrip to place it on the active page.
4. Select elements to move, resize, rotate, crop, stack, align or group them. The right panel has **Element** and **Page** tabs: selecting an element or page opens the matching tab, and you can switch tabs without losing the selection.
5. Use the **Pages** sidebar to move around the document. Drag an interior spread in facing-page mode, or any page in single-page mode, onto the blue insertion line to reorder.
6. Save with **Save** or `Ctrl/Cmd+S`. Enable **Auto-save** beside it to write changed named projects in the background every five minutes.
7. Choose the output color mode and paper profile in **Setup → Print output**, then select **Export PDF**.

## Editing notes

- **Select tool:** drag to move, use handles to resize/rotate, hold `Shift` while moving to constrain an axis, and use the arrow keys to nudge the selection by one point.
- **Cropping:** select an image and choose **Crop**. The crop frame stays fixed while the original image can be moved, scaled, rotated or mirrored.
- **Text:** choose a font from the top toolbar or the right-panel Typography section. Hovering fonts previews them on the selected text. Double-click a text box to edit on the page, or use the Element panel for frame colors, text flow and full-story content.
- **Linked stories:** use **Text flow → Connect to text box…** to continue overflow into another box, including on another page. Double-click a continuation to edit its portion, or choose **Edit full story**.
- **Fonts and images:** text boxes support optional frame fill and stroke; images, rectangles, ellipses and lines support optional strokes. Imported fonts travel inside the project. System fonts used in a document are embedded for portability without appearing as imported media.
- **Pages and spreads:** click a page thumbnail to make it active. Right-click for add, duplicate, delete and ordering actions. In facing-page mode the front and back cover leaves stay fixed while interior spreads can be reordered.
- **Navigation:** scroll with the wheel or scrollbars, use the Hand tool or hold `Space` and drag to pan, and use `Ctrl/Cmd +`/`-`, `Ctrl/Cmd + 0` or `Ctrl/Cmd`+wheel to zoom.
- **Undo/redo:** `Ctrl/Cmd+Z` and `Ctrl/Cmd+Shift+Z`. `Ctrl/Cmd+C`, `Ctrl/Cmd+X` and `Ctrl/Cmd+V` copy, cut and paste selected elements or groups.

## Printing and compatibility

PDF export writes individual pages in reading order with trim and bleed boxes. Text uses shaped Unicode with embedded fonts, vector shapes remain vector, and images are taken from the original media. CMYK output uses the selected ICC profile; custom printer profiles are stored in the project. Images and layout colors are treated as sRGB, and the editing canvas is an RGB preview rather than a soft proof.

Check missing-glyph warnings before exporting, verify that the chosen profile matches your printer’s requirements and inspect a proof before a print run. PDF/X-4 export performs built-in file checks, but is not a substitute for independent certification or the printer’s own preflight.

## License

Zine is released under the MIT License; see [packaging/LICENSE-Zine.txt](packaging/LICENSE-Zine.txt). Bundled fonts, ICC profiles and icons retain their own licenses, included with the application and in [assets/fonts/LICENSE](assets/fonts/LICENSE) and [assets/icons/LICENSE](assets/icons/LICENSE).
