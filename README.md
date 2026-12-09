# mounting

中国户外自然景点与徒步路线记录桌面应用（Tauri 2 + React + Rust）。

## 功能

- 每日一景点（大图 + 名称 + 所属市）
- 探索：省/市联动、高德地图、POI、热门路线
- 路线：Enter 搜索（当前数据源为两步路）
- 历史 / 收藏：去过、收藏、Markdown 备注、本地照片视频
- 设置：推荐区域、存储路径、高德 Key、缓存管理
- 首次启动引导

详细需求见 [docs/PRD.md](docs/PRD.md)。

## 环境要求

- Node.js 18+
- Rust 1.77+（[安装 rustup](https://rustup.rs/)）
- Windows 10+
- 高德开放平台 [API Key](https://lbs.amap.com/)（Web 服务 + JS API）

## 开发

```bash
# 安装依赖
npm install

# 开发模式（需先安装 Rust）
npm run tauri dev
```

## 构建

```bash
npm run tauri build
```

## 首次使用

1. 选择数据存储根目录（将自动创建 `db/`、`media/`、`cache/`）
2. 填写高德 API Key
3. 选择推荐区域（省，默认全省市）
4. 进入应用，后台预拉 POI

POI 缓存位置：

- SQLite：`{存储根目录}/db/mounting.db`（探索/每日一推荐实际读取这里）
- 区县 JSON 备份：`{存储根目录}/cache/poi/`（`{区县码}.pois.json`、进度、街道、中心点）

打包复用：先跑 `npm run sync-poi-seed`，把本地 `cache/poi` 拷到 `src-tauri/resources/poi-cache/`，再提交 git。`npm run tauri build` 也会自动拷一次并打进安装包。新机器 clone 或安装后，首次打开会把这份缓存写入本地库，不必重新拉高德。存储根目录来自本机 bootstrap，或环境变量 `MOUNTING_STORAGE_ROOT`。

## 项目结构

```
src/                 React 前端（pages / components）
src-tauri/src/       Rust 后端（命令、POI、路线 Provider、SQLite）
src-tauri/resources/ 省市区 JSON
sign/                两步路 Node sidecar（签名与 Cookie）
docs/PRD.md          产品需求文档
```

## 说明

- 两步路为 HTTP 适配，站点改版可能导致失效
- 更改存储路径不会自动迁移数据，需手动复制整个目录
- 路线缓存默认 15 天，可在设置中强制刷新
