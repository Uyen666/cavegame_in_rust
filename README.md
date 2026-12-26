<h1 align="center">CaveGame</h1>

<p align="center">
  <strong>High-Performance 3D Voxel Game Engine Built with Rust &amp; Bevy (wgpu / WGSL)</strong><br />
  基於 Rust 與 Bevy 0.14 ECS 打造的無 GC 高效能 3D 體素遊戲引擎與硬核生存開放世界
</p>

<p align="center">
  <img src="https://img.shields.io/badge/Language-Rust_2021-orange.svg?style=flat-square&logo=rust" alt="Rust" />
  <img src="https://img.shields.io/badge/Engine-Bevy_0.14-blue.svg?style=flat-square&logo=bevy" alt="Bevy 0.14" />
  <img src="https://img.shields.io/badge/Graphics-wgpu_(Vulkan%2FDX12%2FMetal)-red.svg?style=flat-square" alt="wgpu" />
  <a href="LICENSE"><img src="https://img.shields.io/badge/License-MIT-brightgreen.svg?style=flat-square" alt="MIT License" /></a>
</p>

<p align="center">
  <a href="#-english">English</a> · <a href="#-繁體中文">繁體中文</a> · <a href="Current.md">Architecture Blueprint</a> · <a href="physic.md">Physics Notes</a>
</p>

---

## 🇺🇸 English

### Overview

**CaveGame** is a GC-free 3D voxel game engine and open-world survival sandbox written in **Rust** on top of **Bevy 0.14 (ECS)** and custom **WGSL** shaders. Instead of naive per-block meshes and discrete collision checks, it implements production-oriented voxel systems from scratch:

- **Modern Voxel Rendering Pipeline**: 1 draw call per `32×32×32` chunk, **AO-Aware Gradient Greedy Meshing** (80%–99% vertex reduction), 32-bit vertex bit-packing, dual Sky/Block BFS lighting, procedural WGSL edge padding (zero T-junction cracks), and GPU-morphed 3D torches.
- **Continuous Collision & Physics**: **Swept AABB CCD** with axis-separated `X → Z → Y` resolution for smooth wall-sliding, crouching (`1.2m`), bunny hopping, fluid buoyancy, and waterfall climbing.
- **Infinite Async World & RLE Storage**: Lock-free data-driven `BLOCK_DEFINITIONS` registry, sparse chunk allocation with vacuum culling, frustum-weighted `AsyncComputeTaskPool` chunk loading with 3D vertical culling and dynamic concurrent dispatch, and asynchronous **RLE** world persistence.
- **Dynamic Fluids & Hardcore Survival**: 5-block lookahead fluid simulation, gravity-driven tree felling (`Timber`), pitch-black nights with 180s torch burn-out, player vitals (stamina, thirst, body temperature, wetness, encumbrance), and deep-cave roof collapse physics requiring oak log supports.

### Quick Start

Prerequisites: [Rust Stable (1.88+)](https://www.rust-lang.org/tools/install) and a Vulkan / DirectX 12 / Metal capable GPU.

```bash
git clone https://github.com/Uyen666/cavegame_in_rust.git
cd cavegame_in_rust

# Run in release mode for full frame rate
cargo run --release
```

*(Dependencies are compiled with `opt-level = 3` in dev profile via `Cargo.toml`, so `cargo run` is also playable during development.)*

---

## 🇹🇼 繁體中文

**CaveGame** 是一款基於 **Rust** 語言與 **Bevy 0.14** ECS 遊戲引擎開發的高效能 3D 體素（Voxel）遊戲引擎與開放世界開發專案。本專案採用無垃圾回收（GC-Free）架構，實作 **AO 輔助型梯度貪婪網格化**、**Swept AABB 連續碰撞（CCD）**、**3D 視錐前向加權非同步區塊加載管線** 與 **智慧動態流體／硬核生存物理**。

## ⚡ 核心技術亮點 (Key Features)

### 🎨 1. 現代極致圖形渲染管線 (Modern Voxel Graphics Engine)
- **單一區塊單一 Draw Call (1 Draw Call per Chunk)**：所有方塊材質在區塊網格化時融合為單一 Mesh。
- **AO 輔助型梯度貪婪網格化 (AO-Aware Gradient Greedy Meshing)**：自動合併相同屬性與平滑雙線型光照梯度的相鄰多邊形，頂點數暴減 **80% ~ 99%**。
- **雙軌光照引擎 (Dual Lighting & Shadow Casting)**：實作分離的 Block Light 與 Sky Light 引擎，支援真實的植被陰影遮擋與晝夜交替，GPU 即時解算最終亮度。
- **32-Bit 頂點位元壓縮 (Vertex Bit Packing)**：將 `x, y, z, face_id, tex_layer` 完美壓縮進單一 `u32` 插槽，降低內存與顯存頻寬消耗。
- **程序化 WGSL 著色器與幾何變形 (GPU Morphing & Edge Padding)**：在 GPU 頂點著色器實施 `0.0005` 格邊緣微外推，徹底絕殺 T-Junction 縫隙。同時針對火把 (`Torch`) 等發光體推入基礎方塊座標，透過 `@builtin(vertex_index)` 與 `face_id` 由 GPU 即時解算出 6x6x10 像素之實體 3D 比例與《Minecraft》原版 16x16 貼圖之精準 UV 映射。`flow_vector` 驅動牆面火把即時抬高貼壁並呈現 15 度自然傾角，並將底座向內嵌入 0.08 單位達成完美嵌合。
- **火把特化物件與射線檢測系統 (Specialized Raycast & Object)**：`BlockType::get_aabb_offsets()` 提供具備**朝向感知 (Direction-Aware)** 的自訂斜向包圍盒，鋼絲選中邊框動態精準貼合牆面傾斜火把。玩家的射線步進實作了 **AABB 二次交點檢測 (Sub-Block Raycast)**，允許射線穿透火把周遭的空氣，實現極致精準的挖除互動。火把頂點 Fullbright 滿亮，並透過嚴格判斷 `is_opaque()` 禁用了火把對鄰居的 AO 陰影投射，完美融入平滑光照 (Smooth Lighting)。
- **數據驅動 Block & Item 註冊表 (Data-Driven Block & Item Registry)**：徹底解耦 `BlockType` 硬編碼分支，採用全域 Static `BLOCK_DEFINITIONS` 實現 0 鎖定開銷與 $O(1)$ 常數直尋。為方塊補全硬度 (`Hardness`)、工具層級 (`Tool Tier`)、最適工具 (`Tool Type`)、掉落物 (`Drop Table`)、音效類別 (`Sound Category`) 與 `SixFaces` 貼圖映射變體，並引進完整 `ItemRegistry` 物品系統。
- **智慧透明度與動態環境 (Alpha Masking & Dynamic Sky)**：玻璃 (`Glass`) 與植被渲染支援精準的 Alpha 裁切與物理 Tint。背景迷霧 (`FogSettings`) 與視窗背景更會根據玩家所處的晝夜狀態（如深邃夜空藍）與眼部地底光照，無縫內插過渡，消除突兀斷層。
- **3D 離屏渲染快捷列 UI 與即時光照廣播**：使用 9 組獨立 3D 相機渲染正宗 Minecraft 風格的多重貼圖方塊，火把在 UI 中以基礎原點座標精準重建。放置/破壞火把時，BFS 光照泛洪波及的所有區塊即時解鎖 `is_lighting_ready`，實現零延遲的光照重烘焙。Raycast 判定支援 `is_torch()` 以允許準星瞄準與挖除互動。

### 🧱 2. 高精度 Swept AABB 物理與運動學 (Continuous Collision & Physics)
- ** Swept AABB 掃掠碰撞 (CCD)**：預先投射速度向量計算碰撞確切時間點 (Time of Impact)，徹底解決高速運動下的穿模（Tunneling）問題。
- **離散軸向獨立解算 (Axis-Separated Resolution)**：獨立進行 **X → Z → Y** 軸碰撞與位移，提供極致絲滑的「貼牆滑行 (Wall Sliding)」手感。
- **Jitter-Free 相機與進階動作**：在 `FixedUpdate` 剛性同步旋轉視角與位移；支援 **蹲下 (1.2m 蹲姿)**、**Bunny Hopping 陸地連跳** 與 **輸入緩衝**。
- **流體物理與海豚跳 (Fluid Buoyancy & Dolphin Jump)**：雙層腳底/頭部水體感知，支援水下阻力、浮力、水面爆發跳躍（海豚跳）與瀑布攀爬。

### 🌍 3. 3D 無限動態世界與手寫 RLE 存檔 (Infinite 3D World & Save System)
- **32x32x32 3D Chunk 網格**：全域使用 3D 座標 `IVec3(cx, cy, cz)` 動態加載與管理。
- **視錐前向加權非同步加載管線 (Async Frustum-Weighted Pipeline)**：基於 `AsyncComputeTaskPool` 以視角前向點積加權排序、遠近分級垂直裁切與動態並發批次派發進行多執行緒地形雕刻與網格生成，零卡頓 (Stutter-Free)。
- **稀疏配置與真空剔除 (Sparse Chunk & Vacuum Culling)**：純空氣區塊完全不產生 Bevy ECS 實體，高空與深層無邊界區域記憶體零佔用。
- **RLE (Run-Length Encoding) 遊程編碼存檔**：手寫高效壓縮演算法，搭配背景 `IoTaskPool` 異步寫入硬碟，防止存檔無限膨脹。

### 🌊 4. 智慧動態流體物理與擴散 (Dynamic Fluid Simulation)
- **雙軌道貪婪網格化 (Dual-Pass Meshing)**：流體採用逐體素 2x2 全域角落動態內插，呈現連續光滑的流動水面斜面。
- **5-Block Lookahead 尋路大腦**：流體具備 5 格遠視懸崖感測能力，支援重力截斷、瀑布落水柱全滿特權與退潮動態重新平衡。
- **雙模態手持交互**：使用 **F 鍵** 進行收水（喚醒退潮連鎖）與放水（注入水源擴散）。

### 🏕️ 5. 硬核真實生存四大系統 (Hardcore Realistic Survival)
- **🪓 樹木重力與 Timber 斧頭砍伐**：空手敲樹幹無木材掉落且上方樹幹受重力整齊下落 1 格（告別浮空樹）；手持斧頭伐木觸發連鎖倒塌，整棵樹崩解並掉落木棒。
- **🌑 真黑極限暗夜與火把燃盡**：著色器去除人造底光，達成 100% 真黑深邃暗夜；放置之火把在 180 秒後燃盡熄滅並動態消除光源；礫石掉落燧石可擊打火花引燃火把。
- **❤️ 玩家生理狀態機與負重系統**：管理生命、體力、口渴、體溫 (37°C) 與潮濕度；疾跑跳躍消耗體力；負重減速；濕身入夜引發失溫，靠近火把可烘烤回暖；右鍵水源解渴。
- **⛏️ 地質跨度、木支架與礦坑坍塌物理**：深層地底 (Y <= 64) 覆岩應力下，開掘大於 4 格開闊空腔若無支護將引發頂板坍塌落石並重創玩家；放置 `OakLog` 木支架可在半徑 4 格內提供安全牽引。

---

## 📂 系統架構與目錄結構 (System Architecture)

```text
CaveGame/
├── Cargo.toml          # Rust 專案與 Bevy / wgpu 依賴配置
├── Current.md          # 系統架構最高指導原則與技術真理藍圖
├── physic.md           # 物理引擎技術專題文檔
├── assets/             # 方塊貼圖 (D2Array) 與資產檔
└── src/
    ├── config.rs       # 全域遊戲常數與渲染視距配置
    ├── main.rs         # Bevy App 進入點、狀態機與 Plugin 註冊
    ├── item/           # 物品與通用背包模組
    │   └── mod.rs      # ItemType, ItemKind, ItemDefinition, ItemRegistry, ItemStack 與 Inventory 組件
    ├── phys/           # 物理碰撞模組
    │   └── swept.rs    # Swept AABB 連續碰撞與離散軸向位移消解
    ├── player/         # 玩家控制器
    │   ├── mod.rs      # 第一人稱視角、第一幀安全傳送、AABB 姿態與快捷列互動
    │   └── vitals.rs   # 玩家生理狀態機 (生命/體力/口渴/體溫/潮濕度/負重)
    ├── render/         # 核心圖形渲染管線
    │   ├── greedy.rs   # AO 輔助型梯度貪婪網格化演算法 (Async)
    │   ├── material.rs # VoxelMaterial 自訂 WGSL 材質管線
    │   ├── particles.rs# 3D 體素碎屑與火花粒子系統
    │   ├── texture_array.rs # Texture2DArray 材質打包管理
    │   └── textures.rs # 資產載入器
    ├── ui/             # 使用者介面與 HUD
    │   ├── debug.rs    # F3 定時除錯疊加層、FPS、生理數據與 F3+C 區塊邊界
    │   ├── hud.rs      # 螢幕底部 3D 離屏渲染 Hotbar HUD、準星與 Vitals 體徵狀態條
    │   ├── inventory.rs# 36 格全功能沉浸式背包管理介面
    │   ├── main_menu.rs# 主選單介面預留
    │   └── settings.rs # 設定選單介面預留
    ├── utils/          # 工具模組 (座標轉換、數學常數、3D DDA 快速體素步進)
    └── world/          # 體素世界核心數據結構與管理
        ├── chunk.rs    # 32x32x32 1D 扁平 ChunkBuffer
        ├── collapse.rs # 地質結構穩定度、礦坑木支架與覆岩應力坍塌物理
        ├── fluid.rs    # BFS 心跳流體擴散與動態平衡
        ├── generator.rs# 二階段無狀態地形生成器 (Fbm + Ridged Noise)
        ├── lighting.rs # 天空光與方塊光雙層 BFS 阻斷與蔓延
        ├── registry.rs # 數據驅動註冊表 (BlockDefinition, BLOCK_DEFINITIONS 靜態無鎖表)
        ├── storage.rs  # RLE 存檔壓縮與異步硬碟持久化
        ├── torch.rs    # 火把 180s 燃盡生命週期、BFS 光源消除與黑煙碎屑
        ├── tree.rs     # 樹木 Timber 連鎖砍伐、葉落掉枝與空手樹幹重力滑落物理
        └── voxel.rs    # 方塊 BlockType 定義與 O(1) 無鎖常數直尋委派
```

---

## 🎮 遊戲控制與操作說明 (Controls & Usage)

| 按鍵 / 操作 | 功能說明 |
| :--- | :--- |
| **W / A / S / D** | 玩家前後左右移動 |
| **滑鼠移動** | 第一人稱視角旋轉 (FPS Camera) |
| **Space (空白鍵)** | 起跳 / 在水中向上游泳與攀瀑 / 旁觀者升空 |
| **Left Ctrl (左 Ctrl)** | 疾跑 / 蹲下 (AABB 高度縮至 1.2m) / 旁觀者降落 |
| **滑鼠左鍵** | 破壞目標方塊 (距離 5.0m Raycast) |
| **滑鼠右鍵** | 放置當前手持快捷列之方塊 |
| **F 鍵** | 流體雙模態交互 (瞄準水體收水退潮 / 瞄準空處注入水源) |
| **數字鍵 1 ~ 9** | 快速切換手持快捷列欄位 (1-9 Slot) |
| **滑鼠滾輪** | 帶有滑順能量池與防越界環形輪詢切換快捷列 |
| **F3** | 開啟 / 關閉 除錯 HUD (座標、FPS、當前手持方塊) |
| **F3 + C** | 開啟 / 關閉 32x32x32 3D 區塊邊界黑色 Wireframe |
| **F4** | 切換 **旁觀者飛行模式 (Spectator Flight Mode)** (無視碰撞穿牆) |
| **P 鍵** | 即時開關平滑光照 (Smooth Lighting & AO) 並重新烘焙網格 |

---

## 🛠️ 快速開始與建置指南 (Getting Started)

### 前置需求 (Prerequisites)
- [Rust Toolchain](https://www.rust-lang.org/) (建議 Stable 1.88 或更新版本，支援 2021 Edition)
- 支援 Vulkan、DirectX 12 或 Metal 的顯示卡與最新驅動程式

### 編譯與執行 (Build & Run)

1. **複製專案庫**：
   ```bash
   git clone https://github.com/Uyen666/cavegame_in_rust.git
   cd cavegame_in_rust
   ```

2. **開發模式開發與執行 (Debug Mode)**：
   ```bash
   cargo run
   ```
   *(註：專案已在 `Cargo.toml` 針對開發模式下的第三方依賴庫開檔 `opt-level = 3` 優化，保證 Debug 模式依然順暢)*

3. **發布模式極限編譯 (Release Mode)**：
   ```bash
   cargo run --release
   ```

4. **VS Code 開發者快速鍵**：
   - 本專案內建 `.vscode/settings.json` 與 `.vscode/tasks.json`，在 VS Code 中直接按下 **`Ctrl + Shift + B`** 即可一鍵編譯並啟動遊戲。

---

## 🚀 未來發展規劃 (Future Roadmap)

CaveGame 目前已完成核心引擎底層（渲染、物理、存檔、流體、UI），未來將持續擴充豐富的遊戲性與系統模組：

### 🧱 1. 多方塊與生態豐富化 (World & Biome Expansion)
- [x] **豐富方塊種類**：新增原木、樹葉、沙子、礫石、礦石（煤、鐵）與玻璃（完美支援非不透明 Culling 防漏光與半透明渲染）。
- [x] **植物與植被生成器**：在地形生成器中整合樹木 (Trees) 的跨區界無縫程序化生成，徹底解決邊界切斷破綻。
- [ ] **多元生態系 (Biomes)**：擴充沙漠、雪原、深海、叢林與地下巨型溶洞特化生態系。

### 💡 2. 動態光源與晝夜交替系統 (Dynamic Lighting & Day/Night Cycle)
- [x] **動態方塊光源**：實裝火把 (Torch)、岩漿 (Lava) 與螢光石，支援動態 0~15 級方塊光 BFS 蔓延與即時網格重烘焙。
- [x] **晝夜交替與太陽月亮**：天空光強隨時間動態漸變，與 Block Light 在 GPU Shader 即時混合，達成恆定發光物體 (火把) 與環境光完美疊加。
- [ ] **動態陰影 (Cascaded Shadow Maps)**：研究整合 `wgpu` 陰影貼圖與體素光照交織。

### 🛠️ 3. 道具背包、合成與裝備系統 (Inventory & Crafting)
- [x] **通用 Inventory & ItemStack 堆疊模型**：實作可擴充槽位 Component、物品數量堆疊、零數量剛性清空與破壞方塊直接自動入包機制。
- [x] **工具耐久度與碎裂系統**：支援鐵鎬等工具耐久度扣減與歸零碎裂清空。
- [x] **雙軌 3D/2D 快捷列 UI 介面**：3D 方塊網格預覽 + 2D 程序化像素 Icon、數量數字標籤與綠/黃/紅動態耐久度血條。
- [ ] **E 鍵背包與物品拖曳介面**：實作 27 格主背包 UI 與滑鼠物品拖抓。
- [ ] **工作台與合成九宮格 (Crafting System)**：經典 2x2 與 3x3 物品配方解算與工具製作。

### 👾 4. 實體與 AI 生物系統 (Entities & Mob AI)
- [ ] **通用 Entity 物理框架**：將 Swept AABB 碰撞擴展支援至所有非玩家實體 (Dropped Items, Mobs)。
- [ ] **掉落物 (Dropped Items)**：破壞方塊後產生微型 3D 浮動方塊，具備旋轉與玩家磁吸拾取體驗。
- [ ] **生物與敵對 AI (Mobs & Pathfinder)**：實裝 3D 體素 A* 尋路算法，引進被動生物（豬、牛）與夜間敵對怪物。

### 🎵 5. 音效與環境音效引擎 (Audio & Ambience)
- [ ] **3D 空間音效**：整合 `bevy_audio` 或 `kira`，實裝基於距離與方向的 3D 腳步聲（區分草地、石頭、水聲）。
- [ ] **環境背景音樂 (BGM)**：洞穴深處與地表動態切換沉浸式背景音樂。

### 🌐 6. 多人在線連線機制 (Multiplayer Networking)
- [ ] **客戶端/伺服器架構 (C/S Networking)**：採用 `renet` 或 `quinn` (UDP/QUIC)，實現區塊同步與多玩家姿態插值。

---

## 📄 技術文件導覽 (Documentation)

詳細的架構說明與物理推導可參考專案內包含的技術文檔：
- 📘 [Current.md](Current.md) — 體素引擎最新完全體架構藍圖與技術規範
- 📙 [physic.md](physic.md) — Swept AABB 碰撞與 Kinematics 物理引擎技術專題

---

## 📜 許可證 (License)

本專案採用 **[MIT License](LICENSE)** 開源許可。

## 最新進度 (2026/08/08)
- **核心 ItemStack 與通用 Inventory 背包模型**: 完成物品堆疊與耐久度模型，徹底重構玩家 Hotbar 為 36 格 ECS Component `Inventory`，實作零數量與碎裂剛性清空。
- **無狀態雙軌 3D/2D Hotbar UI**: 實作 3D 方塊網格預覽、2D 程序化像素 Icon (鐵鎬/煤炭/鐵錠/木棒)、數量數字與動態耐久度血條。
- **直接自動入包 (Direct Auto-Pickup)**: 破壞方塊直接將掉落物放入背包，無縫扣減工具耐久度。
- **通用 Entity 物理組件化**: 封裝 Bevy ECS 物理元件 (RigidBody, AabbCollider, Velocity)，分離碰撞消解邏輯，為未來掉落物與生物系統鋪路。
- **水體網格與浮力熱修復**: 修正 Shader 與 CPU 端的 Packed Data 序列化錯位（根絕頂點尖刺），完善 Chunk 邊界流體更新的聯動，並改進流體感測器的包圍盒掃描範圍。
