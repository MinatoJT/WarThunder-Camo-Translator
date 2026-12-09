# Camo Translator v0.6.0 交接文档

源码维护在 [MinatoJT/WarThunder-Camo-Translator 的 main 分支](https://github.com/MinatoJT/WarThunder-Camo-Translator/tree/main)。用户操作见 [README](README.md)，本页记录维护入口、回归基线和安装包构建方式。

## v0.6 相对 v0.5 的更新

- 新增 **提取模型** 页和 `extract` 命令。从本机游戏读取载具 LOD 0，保留第一套 UV、零件和材质槽，以游戏车型编号命名 ZIP、OBJ 和 MTL。贴图放在 `textures/`，MTL 使用相对路径。输出目录可以保存为默认路径，已有同名 ZIP 时会提示。
- 底色、法线、反射和 AO 输出为 JPG，透明度输出为 PNG。带默认迷彩的材质会把迷彩合成到底色，法线沿用游戏的 DirectX 方向。若贴图缺失或无法解码，界面会列出对应名称。

## v0.5 相对 v0.4 的更新

- 新增 **生成渲染用模型** 页和 `render` 命令，支持 Painter FBX、OBJ 和 PNG。把各材质实际用到的 UDIM 拆成独立材质，导出 `Render.fbx`、`Render.blend` 和贴图报告。支持 PNG 纹理集别名、DirectX 和 OpenGL 法线，以及保存渲染页默认路径。
- 生成 Painter 模型前新增 **UV2 复用检查**。可以按对象、材质槽或游戏节点搜索，筛选涉及 `Reused` 的重叠，在全车预览中定位双方并查看 UV2 重叠范围。报告区分原生和平铺重叠，并统计缺少可用 UV2 的 `Reused` 三角面。
- 重叠列表可按面积升序、降序或 `Reused` 优先排列。模型预览改进了深度判定和边缘采样。调整 Camo 缩放会重新扫描，确认的比例会带到导出页。命令行可用 `prepare --camo-scale` 指定检查比例。
- 准备页换用带模板名称的完整 Painter 设置截图。导出页新增换模教程，说明补选 `Reused` 后如何用新模型保留笔刷位置。

## 当前工作流

在「准备模型」左侧的 **提取模型** 页选择游戏目录、车型和 ZIP 保存目录。命令行可运行 `camo-translator-cli extract --game-root <目录> --vehicle germ_leopard_2a8 --out <目录>`。`--out` 指向放置 ZIP 的目录。导入 OBJ 时让 MTL 和 `textures/` 留在解压后的同一目录。在 Blender 中可从 `textures/` 手动连接法线和 AO。

1. **准备模型。** 用户在 C4D 或 OBJ 源模型中把需要用 Camo 独立上色的面放入 `Reused`，保留原 UV 与材质槽。工具根据位置和原 UV 匹配本机游戏模型，读取默认隐藏面，并在用户确认去留后检查 UV2。继续生成时会写出 Painter 模型、`Painter PNG`、`project.json` 和 `prepare-report.json`。
2. **绘画和导出。** 在 Substance 3D Painter 选择 PBR - Metallic Roughness Alpha-blend (starter_assets) 模板，使用保留每种材质 UV 布局的 UDIM 工作流，选择 DirectX 法线并关闭自动展开。把 8 位 PNG 导出至 `Painter PNG`。漏选面时，修好源模型、重新生成，再用原 Painter 工程的项目配置更换模型并保留笔刷位置。换模后检查 2D 笔刷及几何体遮罩。
3. **回写涂装。** 导出页读取 Painter 项目和 PNG，生成载具 DDS 和 BLK。UV2 检查中确认的缩放比例会带到桌面导出页。色彩补偿、去除载具贴纸和材质通道自选。验收时把涂装放进 `UserSkins`，在游戏内刷新并看实车效果。
4. **生成渲染用模型。** 选择 Painter FBX 或 OBJ、本机 Blender 程序和 PNG 目录。渲染副本为每个有面的材质槽和 UDIM 建一个材质，并把该格 UV 平移回 0–1。FBX 保留 PNG 路径。Blend 会连接 Base Color、Metallic、Roughness、Normal，选择 DirectX 时通过节点翻转法线绿通道。`render-report.json` 记录材质分配、已用贴图、缺图和未用贴图。PNG 改过纹理集名时使用 `原材质槽=PNG纹理集名` 别名。相同流程可通过 `camo-translator-cli render --help` 查看命令行参数。

## 维护入口

| 范围 | 文件 |
|---|---|
| 游戏安装目录、车型目录及原模型匹配 | `src/catalog.rs`、`src/game.rs`、`src/materials.rs`、`src/desktop/game_directory.rs` |
| 游戏模型与贴图提取 | `src/extract.rs`、`src/extract/textures.rs`、`tests/model_extraction.rs` |
| 准备模型、隐藏面、Painter UV 与 FBX | `src/prepare.rs`、`src/visibility.rs`、`src/atlas.rs`、`adapters/cinema4d.py`、`src/fbx.rs` |
| UV2 重叠和面积排序 | `src/uv2.rs`、`src/uv2/area.rs`、`src/desktop/uv2_review.rs`、`src/desktop/model_preview.rs` |
| DDS、BLK、贴纸和色彩补偿 | `src/bake.rs`、`src/dds.rs`、`src/skin_output.rs`、`src/color_adjustment.rs` |
| Blender 渲染副本 | `src/render.rs`、`adapters/render_blender.py` |
| Windows 安装包 | `packaging/windows/build-setup.ps1`、`packaging/windows/setup.nsi` |

`project.json` 保存几何与原 UV、Painter UV、游戏 UV2 的对应，供导出阶段读取。`prepare-report.json` 保存检查结论，UV2 明细位于 `uv2_overlaps`。UV2 检查比较同一张 Camo 图上的实际三角形交集，边或顶点接触不计入。列表面积根据当前比例在 1024 × 1024 网格上估算，占单张 Camo 图的比例，同一区域只计一次。原生重叠和平铺产生的重叠都可查看。哪些面走 Camo 仍由用户通过 `Reused` 决定。

## 验证基线

- `cargo fmt --check` 和 `cargo test --locked` 用于常规验证。UV2 的同贴图、共边、平铺和面积回归在 `tests/uv2_review.rs`，预览的深度与边缘采样测试在 `src/desktop/model_preview.rs`。
- 提取测试检查同名 ZIP 保护、包内命名和相对贴图路径。设置 `CAMO_TEST_GAME_ROOT` 后运行 `cargo test --locked --release --test model_extraction -- --ignored`，默认用豹 2A8，可通过 `CAMO_TEST_EXTRACT_VEHICLE` 指定其他游戏车型编号。
- 本机回归使用豹 2A8 的 C4D 源模型与 90B 的 OBJ。真实模型测试需要设置 `CAMO_TEST_GAME_ROOT`、`CAMO_TEST_C4DPY`、`CAMO_TEST_LEOPARD`、`CAMO_TEST_TYPE90B`，然后运行 `cargo test --locked --release --test real_models -- --ignored`。这些用例需要有原 UV 的模型样本和对应游戏资源。
- 预览修复和面积排序前后，以同一份豹 2A8 源文件、200% 缩放及移除默认隐藏面的设置各生成一次。两份 `project.json` 逐字节一致，18 个 FBX 网格的顶点、拓扑、法线、UV、材质和层级一致。比较 FBX 时，应把每次导出的对象编号映射回对应节点，核对连接关系及相对贴图路径解析出的目标。Cinema 4D 的导出时间、编号及临时路径会影响文件哈希。
- v0.5 打包时用上面的豹 2A8 `Painter.fbx` 和测试 PNG 运行 `render`，把 Body 的两个 UDIM 绑定到改名的纹理集。用 Blender 5.0.1 重新打开 `Render.blend` 和 `Render.fbx`，核对面数、0–1 UV、8 个材质槽、8 张已链接的 PNG 及缺图报告。在 Blend 中检查 Body 的四个通道以及 DirectX 法线绿通道转换。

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

`font` 目录下需要 `NotoSansCJKsc-Regular.otf` 和 `OFL.txt`。依赖已缓存时可以加 `-Offline`。升级版本时同步 `Cargo.toml` 和 `Cargo.lock` 中 Camo Translator 的版本，构建后用安装包的 Windows 产品版本及 CLI 的 `--version` 复核。当前安装包名为 `Camo-Translator-0.6.0-Windows-x64-Setup.exe`，脚本在成功后打印 SHA-256。构建和验收生成的文件放在 `.dev`，源码与文档由 Git 管理。

## 发布 GitHub Release

从上一正式版标签对比即将发布的提交，核对用户可见的功能变化。沿用正式版的 `v0.5`、`v0.6` 标签与标题格式，安装包使用完整的三段版本号。更新 README 的下载入口，在 GitHub Release 保留中英文游戏资源解包提示，分别写更新内容、Windows 安装信息和英文说明。附上与标签同一版本的 Windows x64 Setup，核对资产名和 SHA-256 后发布为正式版，并确认已设为 Latest。
