Camo Translator

在 Windows 10 或 11 x64 安装。桌面界面需要支持 Direct3D 12 的显卡驱动。
安装后从开始菜单打开 Camo Translator。用右上角的菜单切换简体中文或 English。

本工具会解包《战争雷霆》的本地游戏资源。

在「提取模型」中选择本机游戏目录、车型和保存位置。工具以游戏车型编号命名 ZIP，例如 germ_leopard_2a8.zip。包内的 OBJ 保留游戏第一套 UV，MTL 通过相对路径引用 textures 文件夹中的 JPG 和 PNG。解压时保留这三项的目录结构。

1. 选择 War Thunder 安装目录和车型。在源模型里，将需要用 Camo 独立上色的面放入 Reused 对象，保留原 UV 和材质槽。使用 OBJ 可以直接导入，打开 C4D 文件需要现有 Cinema 4D 安装中的 c4dpy.exe。
2. 在工具里生成 Painter 模型。生成前可以检查 UV2 重叠、定位对应面并按面积排序。Substance 3D Painter 选 PBR - Metallic Roughness Alpha-blend (starter_assets) 模板，启用 UV 平铺工作流，保留每种材质的 UV 平铺布局。法线贴图格式选择 DirectX，关闭自动展开。
3. 将 8 位 PNG 导出到项目的 Painter PNG 目录，保留材质槽名和 UDIM 编号。回到工具的「导出涂装」生成 DDS 和 BLK，在游戏里刷新自定义涂装。导出材质需要 Metallic、Roughness、Normal 三张 PNG。

在「导出涂装」中可选用 DDS Builder 的色彩补偿预设，或勾选「去除载具贴纸」替换使用 Camo 遮罩的材质底图。去除贴纸时会一并打包对应的材质通道。

如果漏选了 Reused 的面，修好源模型并重新生成 Painter 模型。在原 Painter 项目的「编辑 → 项目配置」中选择新模型，勾选「保留模型上的笔刷位置」。检查 2D 笔刷和几何体遮罩后，再导出 PNG。

在「生成渲染用模型」中选择 Painter FBX 或 OBJ 和本机的 Blender 程序。工具读取 Painter PNG，按材质槽和 UDIM 分配贴图，生成 Render.fbx、Render.blend 和 render-report.json。Blender 用的法线格式可选 DirectX 或 OpenGL。报告会列出已链接的贴图和缺图。渲染副本会引用原 PNG。

如果反馈问题，请附上车型、导出时选的 Camo 缩放比例、导出报告和游戏内截图。
