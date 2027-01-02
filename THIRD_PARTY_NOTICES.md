# 第三方组件许可

## 截图、贴图与录屏

[截图引擎](host/crates/rustshot) 源自 [RaiShot 989e4d7](https://github.com/ceastld/raishot/tree/989e4d785d51282481f8bf5699c5650780969c0a)，沿用 [MIT 许可](host/crates/rustshot/LICENSE) 和[第三方声明](host/crates/rustshot/THIRD_PARTY_NOTICES.md)。GPUI 的图形库补丁源自 [1da9dab](https://github.com/ceastld/raishot/tree/1da9dab988baec71d8e2f4fdcf8e0a4c92b6b897)，保留 [RaiShot 许可](host/vendor/RaiShot-LICENSE.txt) 和 [GPUI Apache-2.0 许可](host/vendor/gpui/LICENSE-APACHE)。输入触发组件保留 [OmniTrigger MIT 许可](host/crates/rustshot/vendor/omnitrigger/LICENSE)。

EaClip 的 Windows x64 桌面版使用 Visual Studio 提供的 Microsoft Visual C++ 可再发行运行库，[ONNX Runtime 1.24.4](https://github.com/microsoft/onnxruntime/tree/v1.24.4) CPU 运行库、MIT 许可和第三方声明与 OCR 模型及字典均在需要识别时按需获取并校验，来源及许可见截图引擎的第三方声明。

便携包与安装包在 `README.txt` 和 `build-info.json` 的 `thirdPartyNotices` 字段内保留 `LICENSE-RaiShot.txt`、`THIRD_PARTY_NOTICES-RaiShot.md`、`LICENSE-OmniTrigger.txt`、`LICENSE-GPUI-APACHE.txt` 和本声明全文。Quicker 宿主依赖保留该清单字段。ONNX Runtime 的 `LICENSE-ONNXRuntime.txt`、`THIRD-PARTY-ONNXRuntime.txt` 与运行库一起进入按需下载的版本化缓存。

## Windows 数据目录迁移

[junction](https://crates.io/crates/junction/2.1.0) 2.1.0 用于迁移默认数据目录后保留旧路径。

MIT License

Copyright (c) 2020 lzutao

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

## 图标压缩

[miniz_oxide](https://github.com/Frommi/miniz_oxide) 0.9.1 用于构建时压缩图标目录和运行时按需解压。上游以 MIT、Zlib 或 Apache-2.0 许可提供，本项目选用 [Zlib 许可](https://github.com/Frommi/miniz_oxide/blob/4e582392df3a739d2b0dfd2c537dc33e8942be38/miniz_oxide/LICENSE-ZLIB.md)，未修改其源码。

## 剪贴板位图转换

[png](https://crates.io/crates/png/0.18.1) 0.18.1 用于将 Windows 位图编码为 PNG 并保留颜色信息。本项目选用 MIT 许可。

Copyright (c) 2015 nwin

Permission is hereby granted, free of charge, to any
person obtaining a copy of this software and associated
documentation files (the "Software"), to deal in the
Software without restriction, including without
limitation the rights to use, copy, modify, merge,
publish, distribute, sublicense, and/or sell copies of
the Software, and to permit persons to whom the Software
is furnished to do so, subject to the following
conditions:

The above copyright notice and this permission notice
shall be included in all copies or substantial portions
of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF
ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED
TO THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A
PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT
SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY
CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION
OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR
IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER
DEALINGS IN THE SOFTWARE.

[moxcms](https://crates.io/crates/moxcms/0.8.1) 0.8.1 用于生成颜色配置测试样本，也是 image 的依赖。本项目选用 BSD-3-Clause 许可。

Copyright (c) Radzivon Bartoshyk. All rights reserved.

Redistribution and use in source and binary forms, with or without modification,
are permitted provided that the following conditions are met:

1.  Redistributions of source code must retain the above copyright notice, this
    list of conditions and the following disclaimer.

2.  Redistributions in binary form must reproduce the above copyright notice,
    this list of conditions and the following disclaimer in the documentation
    and/or other materials provided with the distribution.

3.  Neither the name of the copyright holder nor the names of its
    contributors may be used to endorse or promote products derived from
    this software without specific prior written permission.

THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS "AS IS"
AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE
IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR PURPOSE ARE
DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT HOLDER OR CONTRIBUTORS BE LIABLE
FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR CONSEQUENTIAL
DAMAGES (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR
SERVICES; LOSS OF USE, DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER
CAUSED AND ON ANY THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY,
OR TORT (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE
OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.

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
