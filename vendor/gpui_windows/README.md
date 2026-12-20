# GPUI Windows renderer for Codex Lite

Source: [Zed gpui_windows at 3e145061](https://github.com/zed-industries/zed/tree/3e145061d861ed32bb6a08dad7b03f2b5e455ad8/crates/gpui_windows).
See LICENSE-APACHE. The rest of GPUI stays at the same upstream revision.

Changes for Windows include a standalone manifest with the upstream workspace
dependencies resolved, lazy reusable Direct3D path surfaces, and an origin
offset in the path shaders. Rectangles cover the clip at native resolution.
The 4x multisampling, absolute gradient coordinates and 2x2 pixel quad
alignment are retained. A sparse pair of paths can still require a full surface.
On smaller workloads a sustained reduction releases the large allocation.
Run windows-lite/tests/Renderer.ps1 from the repository for the offscreen
pixel comparison and resource lifetime tests.
