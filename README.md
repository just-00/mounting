# 走山

中国大陆自然景点与徒步路线桌面应用（Tauri 2 + React + Rust）。数据存在本机。

## 演示

安装包和使用视频在 [`demo（安装包和使用视频）`](demo（安装包和使用视频）)：

| 文件 | 说明 |
| --- | --- |
| [走山示例.mp4](demo（安装包和使用视频）/走山示例.mp4) | 使用演示 |
| [走山_0.1.0_x64-portable.zip](demo（安装包和使用视频）/走山_0.1.0_x64-portable.zip) | Windows x64，解压后运行 `走山.exe`（需 WebView2，Win10/11 一般自带） |
| [走山_0.1.0_aarch64.dmg](demo（安装包和使用视频）/走山_0.1.0_aarch64.dmg) | macOS Apple Silicon |

首次打开：选存储目录，填高德 API Key（[申请](https://lbs.amap.com/)，Web 服务 + JS API）。探索页问答另填模型 Key，可不填。

## 功能

- 每日一景点
- 探索：省/市、高德地图、自然景点、问答推荐
- 路线：两步路搜索
- 历史 / 收藏：去过、收藏、Markdown 备注、本地照片视频
- 设置：推荐区域、存储路径、Key、缓存

## 环境要求

跑安装包：Windows 10+，或 Apple Silicon 的 macOS。

从源码开发和构建：

- Node.js 18+
- Rust 1.77+（[rustup](https://rustup.rs/)）
- 高德 API Key

## 启动、构建

```bash
npm install
npm run tauri dev    # 开发
npm run tauri build  # 打包
```

Windows 产物在 `src-tauri/target/release/bundle/portable/`。macOS 为 dmg。

## 说明

- 换存储路径不会自动搬数据，拷整个目录即可
- 路线依赖两步路页面，站点改版可能失效
