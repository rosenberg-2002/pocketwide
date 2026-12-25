/* AAC-ELD to interleaved 16-bit stereo, with FFmpeg's decoder.
 * Written in C because the Rust side would otherwise have to copy FFmpeg's struct layouts.
 * Follows ZenLink's zlaac.c (GPL-3.0-or-later, Zenvy Zenshiro). */
#include <math.h>
#include <string.h>
#include <libavcodec/avcodec.h>

typedef struct { AVCodecContext *ctx; AVPacket *pkt; AVFrame *frame; } Aac;

void aac_close(Aac *d)
{
    if (!d) return;
    av_frame_free(&d->frame);
    av_packet_free(&d->pkt);
    avcodec_free_context(&d->ctx);
    av_free(d);
}

Aac *aac_open(const uint8_t *config, int len, int rate)
{
    const AVCodec *codec = avcodec_find_decoder(AV_CODEC_ID_AAC);
    Aac *d = av_mallocz(sizeof *d);
    if (!codec || !d) goto fail;
    d->ctx = avcodec_alloc_context3(codec);
    d->pkt = av_packet_alloc();
    d->frame = av_frame_alloc();
    if (!d->ctx || !d->pkt || !d->frame) goto fail;
    d->ctx->extradata = av_mallocz(len + AV_INPUT_BUFFER_PADDING_SIZE);
    if (!d->ctx->extradata) goto fail;
    memcpy(d->ctx->extradata, config, len);
    d->ctx->extradata_size = len;
    d->ctx->sample_rate = rate;
    av_channel_layout_default(&d->ctx->ch_layout, 2);
    if (avcodec_open2(d->ctx, codec, NULL) >= 0) return d;
fail:
    aac_close(d);
    return NULL;
}

/* Decodes one packet. Returns the samples written (both channels), or a negative number. */
int aac_decode(Aac *d, const uint8_t *data, int len, int16_t *out, int room)
{
    int n = 0, r;
    if (len <= 0 || av_new_packet(d->pkt, len) < 0) return -1;
    memcpy(d->pkt->data, data, len);
    r = avcodec_send_packet(d->ctx, d->pkt);
    av_packet_unref(d->pkt);
    if (r < 0) return r;
    while ((r = avcodec_receive_frame(d->ctx, d->frame)) >= 0) {
        const AVFrame *f = d->frame;
        if (f->format != AV_SAMPLE_FMT_FLTP || f->ch_layout.nb_channels != 2 || n + 2 * f->nb_samples > room) {
            av_frame_unref(d->frame);
            return -1;
        }
        for (int i = 0; i < f->nb_samples; i++)
            for (int c = 0; c < 2; c++)
                out[n++] = av_clip_int16(lrintf(((const float *)f->extended_data[c])[i] * 32768.0f));
        av_frame_unref(d->frame);
    }
    return n;
}
