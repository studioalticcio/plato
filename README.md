![Logo](artworks/plato-logo.svg)

*Plato* is a document reader for *Kobo*'s e-readers.

Documentation: [GUIDE](doc/GUIDE.md), [MANUAL](doc/MANUAL.md) and [BUILD](doc/BUILD.md).

## Android / Boox Port

This fork adds Android support, targeting Boox e-ink devices (tested on Note Air 3 BW, 1404x1872 @ 227 PPI). Built with [Claude Code](https://claude.com/claude-code).

**What's added:**
- Native Android app (`android/`) with direct e-ink control via Boox firmware APIs (called by reflection; the proprietary Onyx SDK is not bundled or required)
- OPDS catalog browser — browse feeds, tap to download books
- [Readeck](https://readeck.org) article fetcher — sync articles as EPUBs
- Boox-specific framebuffer, frontlight, and battery backends
- EPD refresh with REAGL waveform, automatic GC interval, and burst detection to reduce flicker

**Building for Android:**
```bash
# Set up NDK
export ANDROID_NDK_HOME=$HOME/Library/Android/sdk/ndk/<version>

# Build Rust
cargo ndk --platform 30 --target arm64-v8a build -p plato-boox -p opds-fetcher -p readeck-fetcher --target aarch64-linux-android

# Copy native libs
cp target/aarch64-linux-android/debug/libplato_boox.so android/app/src/main/jniLibs/arm64-v8a/
cp target/aarch64-linux-android/debug/opds_fetcher android/app/src/main/jniLibs/arm64-v8a/libopds_fetcher.so
cp target/aarch64-linux-android/debug/readeck_fetcher android/app/src/main/jniLibs/arm64-v8a/libreadeck_fetcher.so

# Build APK
cd android && ./gradlew assembleDebug
```

Third-party native libraries (MuPDF, HarfBuzz, FreeType, etc.) must be cross-compiled for `aarch64-linux-android` and placed in `android/app/src/main/jniLibs/arm64-v8a/`. See `thirdparty/build-android.sh`.

## Supported firmwares

Any 4.*X*.*Y* firmware, with *X* ≥ 6, will do.

## Supported devices

- *Libra Colour*.
- *Clara Colour*.
- *Clara BW*.
- *Elipsa 2E*.
- *Clara 2E*.
- *Libra 2*.
- *Sage*.
- *Elipsa*.
- *Nia*.
- *Libra H₂O*.
- *Forma*.
- *Clara HD*.
- *Aura H₂O Edition 2*.
- *Aura Edition 2*.
- *Aura ONE*.
- *Glo HD*.
- *Aura H₂O*.
- *Aura*.
- *Glo*.
- *Touch C*.
- *Touch B*.

## Supported formats

- PDF, CBZ, FB2, MOBI, XPS and TXT via [MuPDF](https://mupdf.com/).
- ePUB through a built-in renderer.
- DJVU via [DjVuLibre](http://djvu.sourceforge.net/index.html).

## Features

- Crop the margins.
- Continuous fit-to-width zoom mode with line preserving cuts.
- Rotate the screen (portrait ↔ landscape).
- Adjust the contrast.
- Define words using *dictd* dictionaries.
- Annotations, highlights and bookmarks.
- Retrieve articles from online sources through [hooks](doc/HOOKS.md) (an example *wallabag* [article fetcher](doc/ARTICLE_FETCHER.md) is provided).

[![Tn01](artworks/thumbnail01.png)](artworks/screenshot01.png) [![Tn02](artworks/thumbnail02.png)](artworks/screenshot02.png) [![Tn03](artworks/thumbnail03.png)](artworks/screenshot03.png) [![Tn04](artworks/thumbnail04.png)](artworks/screenshot04.png)

## Donations

[![Donate](https://img.shields.io/badge/Donate-PayPal-green.svg)](https://www.paypal.com/cgi-bin/webscr?cmd=_s-xclick&hosted_button_id=KNAR2VKYRYUV6)
