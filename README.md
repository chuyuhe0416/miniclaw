# 🦞 MiniClaw

**Lightweight AI Gateway** — Rust 重写的 OpenClaw 核心

## 特性

- ✅ **多 AI 后端支持**：Anthropic Claude、OpenAI GPT、DeepSeek、Gemini、Ollama
- ✅ **Telegram 集成**：开箱即用的 Telegram bot
- ✅ **会话管理**：自动维护对话历史
- ✅ **轻量级**：单二进制 ~3.6MB，内存占用 ~20MB

## 对比

| 指标 | OpenClaw (Node.js) | MiniClaw (Rust) |
|------|-------------------|-----------------|
| 安装体积 | ~1.2 GB | **~4 MB** |
| 启动时间 | 几秒 | **<100ms** |
| 内存占用 | ~700 MB | **~20-50 MB** |
| 运行时依赖 | Node.js 22+ | **无** |

## 快速开始（推荐：Release 二进制）

### 1) 下载并解压

到 GitHub Releases 下载 `miniclaw-linux-x86_64.tar.gz`，然后：
```bash
tar -xzf miniclaw-linux-x86_64.tar.gz
chmod +x miniclaw
```

### 2) 初始化配置

```bash
./miniclaw init
```

- 按提示选择要配置的 provider（API key / OAuth）
- 会生成：
  - `~/.miniclaw/config.toml`
  - `~/.miniclaw/secrets.toml`（自动 chmod 600）

### 3) 运行

前台运行（测试用）：
```bash
./miniclaw daemon
```

或者装成 systemd：
```bash
sudo ./miniclaw install-systemd --enable-now
```

## 从源码构建

```bash
# 安装 Rust
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh

# 构建
cargo build --release

# 运行
./target/release/miniclaw daemon
```

### 3. 使用

在 Telegram 中找到你的 bot，发送消息即可！

命令：
- `/help` - 显示帮助
- `/model` - 查看/切换模型
- `/models` - 列出可用模型
- `/clear` - 清除对话历史
- `/status` - 查看状态

## OAuth 认证（类似 OpenClaw）

支持三种认证方式：

- `openai-codex`（PKCE + Authorization Code）
- `gemini-cli`（Google PKCE + Authorization Code）
- `github-copilot`（GitHub Device Code）

示例：

```bash
# 登录
miniclaw auth login openai-codex
miniclaw auth login gemini-cli
miniclaw auth login github-copilot

# 查看状态
miniclaw auth status

# 注销
miniclaw auth logout openai-codex
```

## 支持的模型

### Anthropic
- `anthropic/claude-sonnet-4-20250514`
- `anthropic/claude-opus-4-20250514`
- `anthropic/claude-3-5-haiku-20241022`

### OpenAI
- `openai/gpt-4o`
- `openai/gpt-4-turbo`
- `openai/o1`
- `openai/o3-mini`

### DeepSeek
- `deepseek/deepseek-chat`
- `deepseek/deepseek-reasoner`

### Gemini
- `gemini/gemini-2.0-flash`
- `gemini/gemini-1.5-pro`

### Ollama (本地)
- `ollama/llama3`
- `ollama/mistral`
- `ollama/qwen2.5`

## 构建

```bash
# 安装 Rust
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh

# 构建
cargo build --release

# 二进制位于 target/release/miniclaw
```

## 许可证

MIT
