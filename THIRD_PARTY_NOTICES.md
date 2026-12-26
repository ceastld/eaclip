# 第三方组件许可

## EaClip 融合版

[RaiShot](https://github.com/ceastld/raishot) 的入口与图形库补丁源自 [1da9dab](https://github.com/ceastld/raishot/tree/1da9dab988baec71d8e2f4fdcf8e0a4c92b6b897)，保留 [MIT 许可](host/vendor/RaiShot-LICENSE.txt) 和 GPUI 的 [Apache-2.0 许可](host/vendor/gpui/LICENSE-APACHE)。实际链接的 RaiShot 提交由 [Cargo.lock](host/Cargo.lock) 和发行包内的 `build-info.json` 固定。融合版随附该提交的 `LICENSE-RaiShot.txt`、`THIRD_PARTY_NOTICES-RaiShot.md`、`LICENSE-OmniTrigger.txt` 与 `LICENSE-GPUI-APACHE.txt`。

Windows x64 融合版使用 Visual Studio 提供的 Microsoft Visual C++ 可再发行运行库。OCR 随附 [ONNX Runtime 1.24.4](https://github.com/microsoft/onnxruntime/tree/v1.24.4) 的 CPU 运行库、MIT 许可 `LICENSE-ONNXRuntime.txt` 和第三方声明 `THIRD-PARTY-ONNXRuntime.txt`。具体模型和字典按需获取，来源及许可见 RaiShot 第三方声明。

## 图标压缩

[miniz_oxide](https://github.com/Frommi/miniz_oxide) 0.9.1 用于构建时压缩图标目录和运行时按需解压。上游以 MIT、Zlib 或 Apache-2.0 许可提供，本项目选用 [Zlib 许可](https://github.com/Frommi/miniz_oxide/blob/4e582392df3a739d2b0dfd2c537dc33e8942be38/miniz_oxide/LICENSE-ZLIB.md)，未修改其源码。

## 更新组件

[alinko-updater](https://github.com/ceastld/alinko-updater) 用于更新清单、下载校验和可回滚安装。

MIT License

Copyright (c) 2026 alinko-updater contributors

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
