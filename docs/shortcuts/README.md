# Inkcap V2 · iOS 分享快捷指令（可选）

1. 在电脑上开启 Inkcap V2 局域网接收。将 iPhone 和电脑连到同一可信网络，HTTP 传输为明文。
2. 在 iPhone 上打开 [Inkcap V2.shortcut](Inkcap%20V2.shortcut)，轻点「添加快捷指令」。
3. 选中一个文件、一张图片或一段文字，轻点「分享」→「Inkcap V2」。
4. 每次按提示输入电脑显示的 `http://主机:端口`（末尾不加 `/`）和 4 位数字 PIN，保留开头的 0。
5. 选「文件」发送原文件，或选「文本」发送 UTF-8 纯文本。首次连接时按提示允许访问电脑，发送后查看服务器返回的结果。

可编辑 [XML 源文件](Inkcap%20V2.wflow)。修改后，在此目录用 macOS 重新签名：

```sh
shortcuts sign --mode anyone --input "Inkcap V2.wflow" --output "Inkcap V2.shortcut"
```
