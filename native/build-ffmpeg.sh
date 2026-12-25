#!/bin/sh
# Downloads FFmpeg and builds only its AAC decoder, once, into .toolchain/ffmpeg.
# Needs gcc, gmake and Git's sh. No --enable-gpl or --enable-version3: this part stays LGPL-2.1+.
set -e
V=9.0.2
cd "$(dirname "$0")/.."
mkdir -p .toolchain/ffmpeg
cd .toolchain/ffmpeg
[ -f ffmpeg-$V.tar.xz ] || curl -fLO https://ffmpeg.org/releases/ffmpeg-$V.tar.xz
echo "8c3850283eb25fa026482078a04051e0be17347b09ef81a0849bec15a96e002e *ffmpeg-$V.tar.xz" | sha256sum -c
[ -d ffmpeg-$V ] || tar xf ffmpeg-$V.tar.xz
cd ffmpeg-$V
export TMPDIR=.
[ -f config.h ] || ./configure --target-os=mingw32 --arch=x86_64 --cc=gcc --enable-static --disable-shared \
  --disable-everything --disable-programs --disable-doc --disable-network --disable-autodetect \
  --disable-avdevice --disable-avformat --disable-avfilter --disable-swscale --disable-swresample \
  --disable-pthreads --disable-w32threads --disable-os2threads --disable-x86asm --disable-debug \
  --enable-avcodec --enable-avutil --enable-decoder=aac
gmake -j"$(nproc)" libavcodec/libavcodec.a libavutil/libavutil.a
