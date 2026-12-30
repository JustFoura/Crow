# Third-party licenses

Crow bundles or links against third-party open source software and third-party provider icons. Each component remains subject to its own license and trademark terms.

## Eruda

Crow for Android bundles Eruda at `android/app/src/main/assets/crow-tools/eruda.js` for on-device page inspection. The upstream license copy is stored alongside it in `android/app/src/main/assets/crow-tools/ERUDA-LICENSE.txt`.

MIT License

Copyright (c) 2016 RedW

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

## Mozilla GeckoView

Crow for Android depends on Mozilla GeckoView (`org.mozilla.geckoview:geckoview`), which is distributed under the Mozilla Public License 2.0 (MPL-2.0): https://www.mozilla.org/en-US/MPL/2.0/

## Chromium

Crow for desktop launches a user-installed Chromium binary over the Chrome DevTools Protocol and does not redistribute Chromium binaries in this repository. Chromium is licensed under its BSD-style and third-party open source licenses: https://chromium.googlesource.com/chromium/src/+/main/LICENSE

## Rust and Android dependencies

Desktop Rust crates are declared in `desktop/Cargo.toml` and `desktop/Cargo.lock`. Android dependencies are declared in `android/app/build.gradle.kts`. All third-party crates and libraries are governed by their respective licenses.

## Search engine icons

The provider logos in `desktop/assets/` (`engine-google.png`, `engine-duckduckgo.png`, `engine-bing.png`) are trademarks of their respective owners and are used only to identify the selectable search providers in the browser UI.
