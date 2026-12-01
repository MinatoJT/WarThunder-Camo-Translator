# Camo Translator v0.5.0 交接文档

源码维护在 [MinatoJT/WarThunder-Camo-Translator 的 main 分支](https://github.com/MinatoJT/WarThunder-Camo-Translator/tree/main)。用户操作见 [README](README.md)，本页记录维护入口、回归基线和安装包构建方式。

## 当前工作流

1. **准备模型。** 用户在 C4D 或 OBJ 源模型中把需要用 Camo 独立上色的面放入 `Reused`，保留原 UV 与材质槽。工具根据位置和原 UV 匹配本机游戏模型，读取默认隐藏面，并在用户确认去留后检查 UV2。继续生成时会写出 Painter 模型、`Painter PNG`、`project.json` 和 `prepare-report.json`。
2. **绘画和导出。** 在 Substance 3D Painter 选择 PBR - Metallic Roughness Alpha-blend (starter_assets) 模板，使用保留每种材质 UV 布局的 UDIM 工作流，选择 DirectX 法线并关闭自动展开。把 8 位 PNG 导出至 `Painter PNG`。漏选面时，修好源模型、重新生成，再用原 Painter 工程的项目配置更换模型并保留笔刷位置。换模后检查 2D 笔刷及几何体遮罩。
3. **回写涂装。** 导出页读取 Painter 项目和 PNG，生成载具 DDS 和 BLK。UV2 检查中确认的缩放比例会带到桌面导出页。色彩补偿、去除载具贴纸和材质通道自选。验收时把涂装放进 `UserSkins`，在游戏内刷新并看实车效果。
4. **生成渲染用模型。** 可从 Painter FBX 或 OBJ 和对应 PNG 生成 `Render.fbx` 与 `Render.blend`。这是独立的渲染流程，按材质槽和 UDIM 分配贴图。

## 维护入口

| 范围 | 文件 |
|---|---|
| 游戏安装目录、车型目录及原模型匹配 | `src/catalog.rs`、`src/game.rs`、`src/materials.rs`、`src/desktop/game_directory.rs` |
| 准备模型、隐藏面、Painter UV 与 FBX | `src/prepare.rs`、`src/visibility.rs`、`src/atlas.rs`、`adapters/cinema4d.py`、`src/fbx.rs` |
| UV2 重叠和面积排序 | `src/uv2.rs`、`src/uv2/area.rs`、`src/desktop/uv2_review.rs`、`src/desktop/model_preview.rs` |
| DDS、BLK、贴纸和色彩补偿 | `src/bake.rs`、`src/dds.rs`、`src/skin_output.rs`、`src/color_adjustment.rs` |
| Blender 渲染副本 | `src/render.rs`、`adapters/render_blender.py` |
| Windows 安装包 | `packaging/windows/build-setup.ps1`、`packaging/windows/setup.nsi` |

`project.json` 保存几何与原 UV、Painter UV、游戏 UV2 的对应，供导出阶段读取。`prepare-report.json` 保存检查结论，UV2 明细位于 `uv2_overlaps`。UV2 检查比较同一张 Camo 图上的实际三角形交集，边或顶点接触不计入。列表面积根据当前比例在 1024 × 1024 网格上估算，占单张 Camo 图的比例，同一区域只计一次。原生重叠和平铺产生的重叠都可查看。哪些面走 Camo 仍由用户通过 `Reused` 决定。

## 验证基线

- `cargo fmt --check` 和 `cargo test --locked` 用于常规验证。UV2 的同贴图、共边、平铺和面积回归在 `tests/uv2_review.rs`，预览的深度与边缘采样测试在 `src/desktop/model_preview.rs`。
- 本机回归使用豹 2A8 的 C4D 源模型与 90B 的 OBJ。真实模型测试需要设置 `CAMO_TEST_GAME_ROOT`、`CAMO_TEST_C4DPY`、`CAMO_TEST_LEOPARD`、`CAMO_TEST_TYPE90B`，然后运行 `cargo test --locked --release --test real_models -- --ignored`。这些用例需要有原 UV 的模型样本和对应游戏资源。
- 预览修复和面积排序前后，以同一份豹 2A8 源文件、200% 缩放及移除默认隐藏面的设置各生成一次。两份 `project.json` 逐字节一致，18 个 FBX 网格的顶点、拓扑、法线、UV、材质和层级一致。比较 FBX 时，应把每次导出的对象编号映射回对应节点，核对连接关系及相对贴图路径解析出的目标。Cinema 4D 的导出时间、编号及临时路径会影响文件哈希。

## 打包 Windows Setup

在 x64 MSVC 构建环境使用 Rust 1.90 或更新版和 Windows SDK。准备 NSIS、UPX 及 Noto Sans CJK SC Regular 2.004 字体原件和许可证。已使用 NSIS 3.12 和 UPX 5.3.0 打包。打包脚本会从 Cargo 读取版本号，构建静态 CRT 的 Windows x64 发布版，并把桌面程序、CLI、字体、使用说明和第三方许可打进安装包。

```powershell
cargo fmt --check
cargo test --locked

$packaging = 'D:\BuildTools'
.\packaging\windows\build-setup.ps1 `
    -MakeNsis (Join-Path $packaging 'nsis-3.12\makensis.exe') `
    -Upx (Join-Path $packaging 'upx-5.3.0-win64\upx.exe') `
    -FontDirectory (Join-Path $packaging 'font') `
    -BuildDirectory '.\.dev\windows-setup\build' `
    -OutputDirectory '.\.dev\windows-setup\dist'
```

`font` 目录下需要 `NotoSansCJKsc-Regular.otf` 和 `OFL.txt`。依赖已缓存时可以加 `-Offline`。升级版本时同步 `Cargo.toml` 和 `Cargo.lock` 中 Camo Translator 的版本，构建后用安装包的 Windows 产品版本及 CLI 的 `--version` 复核。当前安装包名为 `Camo-Translator-0.5.0-Windows-x64-Setup.exe`，脚本在成功后打印 SHA-256。构建和验收生成的文件放在 `.dev`，源码与文档由 Git 管理。
