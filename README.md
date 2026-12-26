# Zine

A compiled, local photo-zine editor in Rust. This MVP implements a working setup → import → compose → save/reopen → RGB or CMYK PDF workflow. Its charcoal interface, darker blue accents, and Lucide vector line icons closely follow the three concept screens in [design](design/README.md).

## Run

With a current stable Rust toolchain installed:

```sh
cargo run --locked
```

Open an existing project:

```sh
cargo run --locked -- --project "/path/to/Coastal Notes.zine"
```

Linux needs a graphical desktop with OpenGL/EGL and a working desktop file-dialog portal (typically supplied by GNOME/KDE). This build uses native **eframe/egui + OpenGL**. It has no browser, webview, account, or runtime service dependency. Windows and macOS builds are intended but have not yet been run on those platforms.

New projects start with **10 pages** and the suggested filename **untitled.zine**. The top bar shows the current saved filename after opening or copying a project.

## Try the included demo

```sh
cargo run --locked --example create_demo -- "/tmp/my-zine-demo/Coastal Notes.zine"
cargo run --locked -- --project "/tmp/my-zine-demo/Coastal Notes.zine"
```

Choose a writable path on your OS. The generator creates an eight-page zine, six managed coastal **illustrations** (synthetic test fixtures, not photographs), and a PDF; it refuses to overwrite an existing project. JPEG/PNG photographs and self-contained SVG graphics can be imported from the app.

A second fixture exercises fonts, paragraph alignment, cross-page text flow and a three-element group:

```sh
cargo run --locked --example typography_demo -- "/tmp/my-zine-type/Typography.zine"
cargo run --locked -- --project "/tmp/my-zine-type/Typography.zine"
```

## Basic workflow

1. Set page dimensions, orientation, facing pages, margins, bleed and background in **Setup**. Its canvas shows the actual publication. Scroll through all spreads vertically and horizontally with the wheel or scrollbars; zoom and position carry across to **Layout**. Choose **Start designing**. To override one page’s background, select its blank area in Layout and use **Page background** in the inspector; **Reset to document default** restores inheritance. Backgrounds fill the PDF bleed too.
2. **Import**, drop, or paste images (Ctrl/Cmd+V or **Paste image**). The first import asks where to save the project, then copies originals beside it. Source files remain untouched. The import chooser reopens in the last confirmed folder, remembered between launches.
3. Drag an image from the centered media strip onto a page, or double-click it to place. New placements keep the original aspect ratio and show the full image within the page margins. A full-image thumbnail follows the pointer while dragging. Drop onto an existing image frame to replace the image without changing frame dimensions. Select a blank page before placing onto it.
4. Move selected objects by dragging; use their resize/rotation handles or precise inspector fields. An image’s normal transform frame follows its cropped bounds, and transforming it also transforms its backing image. Enabled snapping modes apply to moving and resizing. Corner scaling preserves aspect ratio; hold Shift for free scaling. Text, shapes and pictures can have a stroked frame from Appearance in the Element panel; text boxes also support a fill, while pictures do not. Text and shapes have rotation handles too. Hold Ctrl on rotation handles to snap to 5° increments; Ctrl-drag numeric fields for finer adjustment. Hold Shift while moving to constrain horizontal or vertical movement; turning the drag toward the other axis switches the constraint. Ellipse resizing also preserves proportions unless Shift is held. Selection frames and handles remain visible beyond the page and bleed, while artwork stays page-clipped. Use the magnet menu before the alignment buttons to combine Page, Edges, Centers and Equidistant snapping. With Select active, arrow keys nudge the selection by one point (hold to repeat). Only Page is enabled by default; disabling every mode shows “Snapping off.”
5. Activate **Crop** for a selected image. The crop frame remains fixed while you move, scale, or rotate the original image, whose outside area is shown darkened. Resize the crop with its eight edge/corner handles. Use the rotate and mirror symbol buttons beside **Done/Cancel** in the top bar to transform the original around its center while the crop remains fixed. Choose **Done** or press Enter to keep changes; press Esc or **Cancel** to restore the previous crop.
6. Choose Text or Rectangle in the tool rail, then drag on the page to draw it. Ellipse draws a circle by default; hold Shift for free proportions. Lines have draggable endpoints and independent stroke color/width. Empty text hints are visual only and never saved or exported. Double-click a text box to type directly on the page; click outside to finish. Choose an installed supported TrueType font family, use separate **B**/**I**/**U** buttons, and choose left/center/right alignment in the inspector. Select characters while editing to change only their font style, size or underline. Selected system fonts and range formatting travel with the project and PDF. If text cannot fit a line, the box shows “Text too large” as a visual hint. Use **Text flow → Connect to text box…** to flow a story into another box, even on another page. Each linked box retains its own geometry and formatting; only overflow continues into its successor. Double-click a continuation to edit its portion; **Edit full story** opens the first box. Disconnecting preserves both portions. Shift-click elements to select together, then use **Group/Ungroup** and the six alignment buttons above the canvas.
7. Use the vertical **Pages** sidebar to navigate the stack of spread previews. The overview reveals the active page when you select or work on it; browsing other thumbnails remains possible. Toggle **Setup → Spread mode** off for individual pages, or on for facing spreads. Right-click a thumbnail for add, duplicate, delete and page-order actions; these actions now live beside the thumbnails. Drag a row onto the blue insertion line to reorder: individual pages in single-page mode and paired interior spreads in facing mode. The front and back cover leaves stay fixed in facing mode so spreads never break. The cover remains separate; inside/outside guides follow page order.
8. In **Media**, search, filter unused media, create/rename/delete folders, and move assets through the folder selector or by dropping them on a folder. Images, Vector graphics and Fonts categories choose the media type; the grid slider spans 64–420 px. Double-click to place on the current page.
9. **Save** (Ctrl/Cmd+S). Enable **Auto-save** beside Save to write changed projects every five minutes in the background. Save once to choose the location; the toggle starts off each session. **Project → Copy Project To…** copies the document and its originals together. **Project → Recover autosave** restores the latest separate recovery file.
10. In **Setup → Print output**, choose **RGB review**, **CMYK print** or **PDF/X-4** and the paper profile. PDF/X-4 adds built-in file checks; independent certification remains a separate release step. Three profiles are included for FOGRA51/52/39; import a printer’s ICC/ICM profile when required. **Export PDF** shows preflight, then exports individual pages from original media on a worker thread.

The title bar has three equal-width workspace tabs and native minimize, maximize/restore and close buttons. Drag its empty area to move the window, or double-click to maximize/restore. Setup and Layout share a 320 px left panel and 46 px workspace header.

Undo is Ctrl/Cmd+Z; redo is Ctrl/Cmd+Shift+Z. Delete removes a selected layout object when text fields are not focused. Native text fields support their usual clipboard shortcuts. Use the Hand tool or hold Space and move the pointer or scroll on a touchpad over the canvas to pan without a mouse button. Ctrl+/− and Ctrl+scroll zoom the document. Ctrl+C/Ctrl+V copy and paste elements or groups on the active page; Ctrl+X or the scissors tool cuts them to the clipboard. Drag a selected element/group onto another page to transfer it. Rectangles and ellipses have independent fill/stroke colors, stroke width and rotation. Color swatches open a popup containing the full picker, colors currently used in the document, and an eyedropper with a live cursor preview.

## MVP boundaries

PDFs include original-resolution images, vector rectangles/ellipses/lines, shaped Unicode text with the selected fonts embedded, and trim/bleed boxes. CMYK output uses an ICC color-management engine and embeds the selected output profile; custom profiles travel with the project. Images and layout colors are currently treated as sRGB. The editing canvas is an RGB preview without soft proofing.

OpenType shaping, bidi rendering and Unicode PDF output are available for glyphs covered by the selected fonts. TrueType faces in TTC/OTC collections are extracted portably. CFF/CFF2 outlines, real-platform IME acceptance, variable-font axis controls, automatic font fallback, font subsetting, reusable paragraph styles, independent PDF/X certification, spot colors, overprint and comprehensive production preflight remain unfinished. Missing glyphs show an actionable canvas warning and explicit export error. Visual bidi/grapheme editing and rotated inline selection are implemented; synthetic IME events are tested. Confirm the printer’s required profile and inspect a proof before a print run. Unimplemented controls remain visible and disabled; visual fidelity is close to the references, without a claim of pixel identity.

See the complete [MVP feature and remaining-work inventory](docs/mvp-status.md), [implementation plan](docs/implementation-plan.md), [core/storage notes](docs/core-notes.md), [export notes](docs/export-notes.md), [PDF/X-4 export and certification gate](docs/pdfx.md), [native packaging](docs/packaging.md), [typography and linked stories](docs/typography-notes.md), [grouping and alignment](docs/grouping.md), [snapping and page backgrounds](docs/snapping-and-backgrounds.md), [media import and preview performance](docs/media-import.md), [print color and profile guidance](docs/color-profiles.md), [ICC profile licenses/provenance](assets/profiles/NOTICE.md), [font license](assets/fonts/LICENSE), and [Lucide/Feather icon licenses](assets/icons/LICENSE).

## Verify

```sh
cargo fmt --check
cargo test --locked
cargo clippy --locked --all-targets -- -D warnings
```

The native smoke runner captures Setup, Layout, Crop, Media, inline text, grouping, linked-text controls and page backgrounds, then exits:

```sh
cargo run --locked -- --project "/path/to/demo.zine" --smoke-dir "/tmp/zine-screens"
```

Verification results are recorded in the [development log](docs/development-log.md), including the typography, linked-story and grouping tests, formatting, strict Clippy and locked native build. Tests exercise project portability after removing external sources, partial imports, independent affine image crops, crop pointer interactions, inline text, undo/redo, ICC conversion, embedded PDF resources/content/geometry, shared Setup/Layout document position, centered drops and native window controls. Previews decode on bounded background workers and prewarm before entering Layout, with a 32-texture cache. Native screenshot verification and PDF rendering supplement those tests; they are not cross-platform release certification.

## Current interface

Captured from the native MVP with the offline demo, rather than generated UI concepts:

![Native Layout workspace](docs/screenshots/layout-refinements.png)

[Setup screenshot](docs/screenshots/setup.png) · [Crop screenshot](docs/screenshots/crop.png) · [Media folders and filters](docs/screenshots/media-folders.png) · [Inline text controls](docs/screenshots/range-formatting.png) · [System fonts](docs/screenshots/typography.png) · [Grouping](docs/screenshots/grouping.png) · [Text flow](docs/screenshots/text-flow.png) · [Page backgrounds](docs/screenshots/page-background.png) · [Ellipses and lines](docs/screenshots/shapes.png) · [Crop actions](docs/screenshots/crop-actions.png) · [Shape PDF proof](docs/screenshots/shapes-pdf.png) · [PDF/X-4 Setup](docs/screenshots/pdfx4-setup.png)


## Release bundles and print automation

Build native installers on each platform from the root `packager.toml` with `cargo packager --release`: Linux AppImage, Windows MSI, and macOS DMG. The config bundles icons and license/notice resources; outputs go to `target/packages/`. Native build and smoke-check jobs are defined in `.github/workflows/`; no release is published automatically. See [packaging.md](docs/packaging.md) for prerequisites, runtime requirements, and remaining signing/validation steps.

The executable can export/check without opening a window:

```sh
zine --export-pdf Project.zine Print.pdf --pdfx-4 --report builtin.json
zine --check-pdfx4 Print.pdf --report builtin.json
```

The [PDF/X release gate](docs/pdfx.md) requires an actual independent preflight report before passing. The generated sample has passed the built-in checks and independent parsing/rendering, while formal preflight remains pending.

GNOME’s “disable touchpad while typing” setting can suppress one-finger trackpad movement while Space is held, before Zine receives it. This desktop setting is unchanged. Use the Hand tool without holding Space on affected trackpads.

Open the [32-page feature-showcase project](docs/feature-showcase.zine) in Zine, or read its [PDF preview](docs/feature-showcase.pdf). The [maintenance guide](docs/feature-showcase.md) explains how future feature changes extend and regenerate it.

Text boxes have independent frame fill/stroke colors and stroke width, separate from text ink. See the [remaining-work proposal](docs/remaining-work-plan.md) for milestones and acceptance checks.

Font selection is available both in the right-panel Typography section and the contextual top toolbar for selected text. Its scrollable menu groups fonts used in the document, imported fonts and system fonts; font names preview their typeface, hover temporarily previews the selected text, and Add font remains below the list. Imported supported fonts are embedded in the project. Media uses Images, Vector graphics and Fonts categories. Groups scale proportionally and rotate through their own frame; ungrouping retains the result. The right panel has Element and Page tabs: selecting an element or page opens the matching tab, while switching tabs manually keeps the selection. Hovering an element or group name in the Page or group element list outlines its frame in gold on the page, including over selected artwork. In Arrange, Group/Ungroup precedes Duplicate and Delete. Name and lock elements in the inspector, and select individual members through those lists. Incoming and outgoing flow controls use current names.

On startup, recovery choices cover recent named projects and unfinished untitled sessions. A project lease prevents concurrent cooperating editors. Background import/export supports safe cancellation and per-file import results. Native input-method and physical power-loss acceptance across platforms remains pending.
