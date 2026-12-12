# StepThumbs

Fast 3D thumbnails for Windows Explorer, ready before you need them.

I've used F3D for a long time and truly appreciate it, but the time has come for
an upgrade.

![STEP thumbnails](assets/thumbnails.png)

- **Very low resource usage.** Zero CPU/GPU work between events and about 9 MB
  RAM idle in the tray, with rendering and settings unloaded after a minute
  without work. Filesystem changes wake preflighting; no Windows service or
  periodic rescans.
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
- **STEP, STP, STL and GLB.** Use model colours, set a default colour for
  uncoloured STEP and STL, and adjust the viewing angles, edges, ambient
  occlusion and background.
  The live preview works with the supplied model or your own.
- **A quiet 3D tray icon.** Open activity, cache usage and settings from the tray,
  choose folders and file types, and cap model size and background workers.

## Install

1. Download the [installer from Releases](https://github.com/stg/StepThumbs/releases/latest)
   or [build it from source](#build), then run the installer.
2. Open **StepThumbs** from the Windows Start menu. Its **3D** icon appears in the
   tray; check the hidden-icons arrow if you don't see it.
3. Right-click the icon and choose **Configure** to open **File types**.
4. Tick the extensions you want, click **Install selected preview hooks**, then
   choose **Yes** to replace the listed providers.

   Optionally select **Start with Windows** under **Settings** and click
   **Save settings**.
5. Use **Large icons** or **Extra large icons** in Explorer to see the thumbnails.

<img src="assets/file-types.png" width="640" alt="StepThumbs File types settings with extension checkboxes, provider status and the install button">

Uninstall through Windows Settings; previous providers are restored where
StepThumbs still owns the hooks. Settings and cached images are kept.

Requires Windows 10/11 (64-bit), with a modern CPU and compatible GPU.

## Build

Clone with `--recurse-submodules`. With Rust/MSVC and the Windows SDK installed:

```sh
cargo build --release --locked
```

`cargo xtask dist` builds the installer in `dist/` with Inno Setup 7.1.1 installed.

## Version history

### Rendering evolution

[![Six versions of the bundled STEP preview in three columns and two rows](assets/preview-evolution.png)](assets/preview-evolution.png)

| Version | Key improvements |
| --- | --- |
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
