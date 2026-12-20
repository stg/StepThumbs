# StepThumbs

A Rust app for fast 3D thumbnails in Windows Explorer, with [interactive 3D viewing](#viewer).

I've used F3D for a long time and truly appreciate it, but the time has come for
an upgrade.

![STEP thumbnails](assets/thumbnails.png)

- **Very low resource usage.** Zero CPU/GPU work between events and about 7 MB
  of RAM for the idle tray process on the tested system. The rendering engine
  and settings unload after a minute without work. Filesystem changes wake
  preflighting without a Windows service or periodic rescans.
- **Designed to stay out of your way.** Low CPU and RAM use, low-priority
  preflighting and a tray icon matching Windows' standard icons keep its impact
  on your system small.
- **About 5× faster on the tested assembly.** My 6.7 MB STEP assembly took about
  a second with the modified Look renderer, against 5–6 seconds with F3D.
  A cached thumbnail returned in 16 ms.
- **Preflight means previews are ready before you browse.** After the first scan,
  it watches for changed models and renders them at low priority; an Explorer
  cache miss gets foreground priority.
- **Windows clearing its cache doesn't mean starting over.** StepThumbs keeps
  its own disk cache, which Explorer's thumbnail provider reads directly without
  waking the renderer.
- **STEP, STP, STL, GLB and 3MF.** Use model colours, set a default colour for
  uncoloured geometry, and adjust the viewing angles, edges, ambient
  occlusion and background.
  The live preview works with the supplied model or your own.
- **A quiet 3D tray icon.** Open activity, cache usage and settings from the tray,
  choose folders and file types, and cap model size and background workers.

## Viewer

Rotate, pan and zoom through STEP, STP, STL, GLB and 3MF models in real time. Open a
model from Explorer or launch **StepThumbs Viewer** from the Start menu.

[![StepThumbs Viewer showing a STEP assembly, rendering controls, object list and engineering scale bar](assets/viewer.png)](assets/viewer.png)

- **Inspect subassemblies.** Expand the assembly tree and select parts in the
  tree or in the model. Hide, show or isolate individual parts and whole
  subassemblies.
- **Read the model at scale.** Use an adaptive metric or imperial grid and an
  orthographic scale bar. Files without a declared scale use model units.

### How to use

| Control | Action |
| --- | --- |
| Left-drag | Rotate the model. |
| Middle- or right-drag | Pan the view. |
| Mouse wheel | Zoom towards the pointer or scroll the Objects list. |
| Click | Select a part in the model or a row in the Objects list. Click empty space to clear the selection. |
| <kbd>Shift</kbd>+click | Add or remove a part or row from the selection. |
| <kbd>Ctrl</kbd>+click | Select the assembly branch of the clicked part in the model. |
| <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+click | Add or remove that assembly branch from the selection. |
| Click an eye | Toggle visibility for the row. If multiple rows are selected, clicking an eye on any selected row applies the same visibility to all of them. |
| <kbd>Shift</kbd>+click an eye | Isolate that part or branch. Repeat on the same eye to restore the previous visibility. |
| <kbd>Ctrl</kbd>+click an eye | Frame that part or branch at the current rotation. |
| <kbd>F</kbd> | Reset the camera. |
| <kbd>G</kbd> | Toggle the grid on its last-used plane. |
| <kbd>Ctrl</kbd>+<kbd>O</kbd> | Open a model. You can also double-click the empty viewport. |
| <kbd>P</kbd> | Switch between orthographic and perspective views. |
| <kbd>H</kbd> | Hide the selection. |
| <kbd>S</kbd> | Show all parts. If all parts are already visible, isolate the selection. |
| <kbd>Esc</kbd> | Clear the selection. |

Drag a STEP, STP, STL, GLB or 3MF file from Explorer onto the viewer to load it.

3MF support covers triangle meshes, build placements, named components, model
units, base material colours, and vertex colours. Production Extension
references let the viewer open projects whose meshes are stored in separate
parts of the package. Packages that require texture or composite material
properties, or the Production Alternatives Extension, need corresponding
extension support.

## Install

1. Download the [installer from Releases](https://github.com/stg/StepThumbs/releases/latest)
   or [build it from source](#build), then run the installer.
2. Open **StepThumbs** from the Windows Start menu to see Activity. Its **3D**
   icon appears in the tray.
3. Switch to **File types**. You can also get there by right-clicking the tray
   icon and choosing **Configure**.
4. Under **Thumbnail providers**, tick the formats you want Explorer to show as
   thumbnails. Click **Install selected preview hooks** and confirm the provider
   changes. Use **Large icons** or **Extra large icons** in Explorer to see them.
5. Under **Viewer associations**, tick the formats you want to open in the viewer
   and click **Register selected types**. Right-click a model in Explorer and
   choose StepThumbs from **Open with**. To open models by double-clicking, use
   **Default apps** to set **StepThumbs Viewer** as the default for those formats.

<a href="assets/file-types.png"><img src="assets/file-types.png" width="640" alt="StepThumbs File types settings showing thumbnail providers on the left and viewer associations on the right"></a>

To launch StepThumbs at sign-in, select **Start with Windows** under **Settings**
and click **Save settings**.

Uninstall through Windows Settings; previous providers are restored where
StepThumbs still owns the hooks. Settings and cached images are kept.

Requires Windows 10/11 (64-bit), with a modern CPU and compatible GPU.

## Build

Clone with `--recurse-submodules`. With Rust/MSVC and the Windows SDK installed:

```sh
cargo build --release --locked
```

For local builds and tests in PowerShell, use `.\scripts\build-local.ps1`
or `.\scripts\build-local.ps1 Test` to clean up temporary Cargo output automatically.

`cargo xtask dist` builds the installer in `dist/` with Inno Setup 7.1.1 installed.

## Version history

### Rendering evolution

[![Six versions of the bundled STEP preview in three columns and two rows](assets/preview-evolution.png)](assets/preview-evolution.png)

| Version | Key improvements |
| --- | --- |
| [1.1.1](https://github.com/stg/StepThumbs/releases/tag/v1.1.1) | Viewer rendering fixes for dense meshes and translucent models, plus support for flattened 3MF placements. |
| [1.1.0](https://github.com/stg/StepThumbs/releases/tag/v1.1.0) | 3MF thumbnails and viewing, with assembly structure, model units, standard colours, and geometry from compatible slicer projects. |
| [1.0.1](https://github.com/stg/StepThumbs/releases/tag/v1.0.1) | Faster thumbnail previews, cleaner Configuration, and Viewer updates including Start menu launch, remembered layout, and Ctrl+click part framing. |
| [1.0.0](https://github.com/stg/StepThumbs/releases/tag/v1.0.0) | Interactive 3D viewer with assembly browsing, per-part visibility and engineering units. Viewer associations are configured independently of thumbnail providers. |
| [0.5.5](https://github.com/stg/StepThumbs/releases/tag/v0.5.5) | Directional, Softbox, and five-spotlight Studio lighting. Separate Gloss, Semi, Satin, and Matte finishes. New settings default to Softbox and Satin. |
| [0.5.4](https://github.com/stg/StepThumbs/releases/tag/v0.5.4) | Antialiased edges with a 2 px default, smooth shading on curved STEP surfaces, and less ambient occlusion banding. |
| [0.5.3](https://github.com/stg/StepThumbs/releases/tag/v0.5.3) | Adjustable thumbnail viewing angles with live preview. The default view keeps existing cached thumbnails. |
| [0.5.2](https://github.com/stg/StepThumbs/releases/tag/v0.5.2) | More accurate nested STEP assemblies, spline trims, and small details. Added a default model colour setting. |
| [0.5.1](https://github.com/stg/StepThumbs/releases/tag/v0.5.1) | Time limits for Explorer requests, better handling of concurrent requests, and automatic recovery from failed folder watches. |
| [0.5.0](https://github.com/stg/StepThumbs/releases/tag/v0.5.0) | GPU edges with fractional widths and a gradual crease fade from 30° to 60°. |
| [0.4.0](https://github.com/stg/StepThumbs/releases/tag/v0.4.0) | Separate tray and rendering processes reduced idle memory from about 29 MB to 9 MB. Explorer reads cached thumbnails without starting the renderer. |
| [0.3.6](https://github.com/stg/StepThumbs/releases/tag/v0.3.6) | App version visible in Settings at higher display scaling, plus updated README examples and installation instructions. |
| [0.3.5](https://github.com/stg/StepThumbs/releases/tag/v0.3.5) | Reduced idle memory by loading settings controls and the preview worker on demand. |
| [0.3.4](https://github.com/stg/StepThumbs/releases/tag/v0.3.4) | Native settings controls, folder pickers, and a live preview with a bundled STEP model. |
| [0.3.3](https://github.com/stg/StepThumbs/releases/tag/v0.3.3) | Kept the tray responsive during imports, limited diagnostics for malformed files, and released idle import workers. |
| [0.3.2](https://github.com/stg/StepThumbs/releases/tag/archive-0.3.2) | Limited import time, reused importers, and tracked cache usage incrementally. |
| [0.3.1](https://github.com/stg/StepThumbs/releases/tag/archive-0.3.1) | Added cache cleanup, model size limits, and parallel background rendering. |
| [0.3.0](https://github.com/stg/StepThumbs/releases/tag/v0.3.0) | Introduced native Explorer thumbnails, a persistent thumbnail cache, and the tray app. |

See [Releases](https://github.com/stg/StepThumbs/releases) for downloads and release notes.

## Credits

MIT licensed. Rendering is based on the excellent
[Look](https://github.com/stefangolas/look) by Stefan Golas and contributors.
[Our fork](https://github.com/stg/look/tree/stepthumbs-renderer-rebased) retains its
MIT OR Apache-2.0 license. Look's STEP coverage is incomplete.

Thanks also to [F3D](https://f3d.app/), the fast and minimalist 3D viewer by the
F3D-APP Foundation. It remains selectable if installed separately.
