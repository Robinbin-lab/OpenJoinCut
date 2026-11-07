// Direct packet remux for local macOS builds. No decoder or encoder is opened.
// The narrowly detected broken-CFR AVC case reconstructs presentation order
// from libavcodec's H.264 parser, retaining every coded video/audio packet.
#include <errno.h>
#include <fcntl.h>
#include <libavcodec/avcodec.h>
#include <libavcodec/bsf.h>
#include <libavformat/avformat.h>
#include <libavutil/avutil.h>
#include <libavutil/dict.h>
#include <libavutil/mathematics.h>
#include <libavutil/opt.h>
#include <limits.h>
#include <math.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <unistd.h>

typedef int (*Control)(void *, double);
typedef struct {
    Control control;
    void *opaque;
} Interrupt;
typedef struct {
    int fd;
    Interrupt *interrupt;
} FileIO;
typedef struct {
    AVFormatContext *f;
    AVIOContext *io;
    FileIO file;
    int v, a, repair, delay, audio_samples;
    int64_t span, frames, audio_frames, step, audio_span, short_audio_packets;
    AVRational fps;
} Input;
static int interrupt_io(void *arg) {
    Interrupt *i = arg;
    return i->control(i->opaque, -1);
}
static int64_t us(int64_t t, AVRational tb) { return av_rescale_q(t, tb, AV_TIME_BASE_Q); }
// Large sequential buffers avoid alternating tiny reads/writes on the same HDD.
// Use only public custom-AVIO APIs; the parser and muxer still own packet handling.
static int file_read(void *opaque, uint8_t *buffer, int size) {
    FileIO *f = opaque;
    if (interrupt_io(f->interrupt))
        return AVERROR_EXIT;
    ssize_t n;
    do {
        n = read(f->fd, buffer, size);
    } while (n < 0 && errno == EINTR);
    return n < 0 ? AVERROR(errno) : n == 0 ? AVERROR_EOF : (int)n;
}
static int file_write(void *opaque, const uint8_t *buffer, int size) {
    FileIO *f = opaque;
    if (interrupt_io(f->interrupt))
        return AVERROR_EXIT;
    int done = 0;
    while (done < size) {
        ssize_t n = write(f->fd, buffer + done, size - done);
        if (n < 0 && errno == EINTR)
            continue;
        if (n <= 0)
            return AVERROR(n < 0 ? errno : EIO);
        done += n;
    }
    return done;
}
static int64_t file_seek(void *opaque, int64_t offset, int whence) {
    FileIO *f = opaque;
    if (whence & AVSEEK_SIZE) {
        struct stat st;
        return fstat(f->fd, &st) < 0 ? AVERROR(errno) : st.st_size;
    }
    off_t p = lseek(f->fd, offset, whence & ~AVSEEK_FORCE);
    return p < 0 ? AVERROR(errno) : p;
}
static int file_open(AVIOContext **io, FileIO *file, const char *path, int writing, Interrupt *interrupt) {
    file->fd = open(path, writing ? (O_WRONLY | O_CREAT | O_TRUNC) : O_RDONLY, 0600);
    file->interrupt = interrupt;
    if (file->fd < 0)
        return AVERROR(errno);
    const int size = 8 * 1024 * 1024;
    unsigned char *buf = av_malloc(size);
    if (!buf) {
        close(file->fd);
        file->fd = -1;
        return AVERROR(ENOMEM);
    }
    *io = avio_alloc_context(buf, size, writing, file, writing ? NULL : file_read,
                             writing ? file_write : NULL, file_seek);
    if (!*io) {
        av_free(buf);
        close(file->fd);
        file->fd = -1;
        return AVERROR(ENOMEM);
    }
    return 0;
}
static void file_close(AVIOContext **io, FileIO *file) {
    if (*io) {
        av_freep(&(*io)->buffer);
        avio_context_free(io);
        close(file->fd);
        file->fd = -1;
    }
}
static void close_input(Input *i) {
    avformat_close_input(&i->f);
    file_close(&i->io, &i->file);
}
static int open_input(Input *i, const char *path, int audio_index, Interrupt *interrupt) {
    i->f = avformat_alloc_context();
    if (!i->f)
        return AVERROR(ENOMEM);
    int opened = file_open(&i->io, &i->file, path, 0, interrupt);
    if (opened < 0)
        return opened;
    i->f->pb = i->io;
    i->f->flags |= AVFMT_FLAG_CUSTOM_IO;
    i->f->interrupt_callback = (AVIOInterruptCB){interrupt_io, interrupt};
    int r = avformat_open_input(&i->f, path, NULL, NULL);
    if (r < 0)
        return r;
    r = avformat_find_stream_info(i->f, NULL);
    if (r < 0)
        return r;
    i->v = i->a = -1;
    for (unsigned s = 0; s < i->f->nb_streams; s++) {
        if (i->v < 0 && i->f->streams[s]->codecpar->codec_type == AVMEDIA_TYPE_VIDEO) i->v = s;
        if (audio_index == -2 && i->a < 0 && i->f->streams[s]->codecpar->codec_type == AVMEDIA_TYPE_AUDIO) i->a = s;
    }
    if (audio_index >= 0) {
        if ((unsigned)audio_index >= i->f->nb_streams || i->f->streams[audio_index]->codecpar->codec_type != AVMEDIA_TYPE_AUDIO)
            return AVERROR_STREAM_NOT_FOUND;
        i->a = audio_index;
    }
    return i->v < 0 ? i->v : 0;
}
static int same_rational(AVRational a, AVRational b) { return av_cmp_q(a, b) == 0; }

// The UI and export use exactly the same bounded, parser-only inspection.
// B pictures alone are normal: require actual POC reordering AND flattened PTS.
typedef struct {
    int sampled, b_frames, reordered, equal, anomaly, repairable;
    const char *status, *reason;
} TimingCheck;
static int inspect_timing(Input *i, TimingCheck *check) {
    memset(check, 0, sizeof(*check));
    check->status = "unsupported";
    check->reason = "codec";
    AVStream *v = i->f->streams[i->v], *a = i->a >= 0 ? i->f->streams[i->a] : NULL;
    i->fps = v->avg_frame_rate;
    i->frames = v->nb_frames;
    i->audio_frames = a ? a->nb_frames : 0;
    // AAC-LC commonly has 1024 samples; HE-AAC's SBR output commonly has
    // 2048. Use the discovered codec parameters, never infer from the name or
    // assume one fixed AAC clock. Zero means unknown and is not safe to repair.
    i->audio_samples = a ? a->codecpar->frame_size : 0;
    if (v->codecpar->codec_id != AV_CODEC_ID_H264)
        return 0;
    AVCodecContext *codec = avcodec_alloc_context3(NULL);
    AVCodecParserContext *parser = av_parser_init(AV_CODEC_ID_H264);
    AVPacket *packet = av_packet_alloc();
    int ret = 0, progressive = 1, constant = 1, poc_valid = 1;
    int64_t previous = AV_NOPTS_VALUE, previous_display = -1, gop = 0, step = 0, displays[128];
    if (!codec || !parser || !packet) {
        ret = AVERROR(ENOMEM);
        goto done;
    }
    if ((ret = avcodec_parameters_to_context(codec, v->codecpar)) < 0)
        goto done;
    parser->flags |= PARSER_FLAG_COMPLETE_FRAMES;
    while (check->sampled < 128 && (ret = av_read_frame(i->f, packet)) >= 0) {
        if (packet->stream_index == i->v) {
            uint8_t *data;
            int size;
            ret = av_parser_parse2(parser, codec, &data, &size, packet->data, packet->size, packet->pts,
                                   packet->dts, packet->pos);
            if (ret < 0)
                goto done;
            int n = check->sampled;
            if (parser->key_frame == 1 && parser->output_picture_number == 0)
                gop = n;
            if (!n && (parser->key_frame != 1 || parser->output_picture_number != 0))
                poc_valid = 0;
            int64_t display = gop + parser->output_picture_number / 2;
            if (parser->output_picture_number < 0 || parser->output_picture_number % 2)
                poc_valid = 0;
            for (int k = 0; k < n; k++)
                if (displays[k] == display)
                    poc_valid = 0;
            displays[n] = display;
            check->reordered += previous_display >= 0 && display < previous_display;
            previous_display = display;
            check->sampled++;
            check->equal += packet->pts != AV_NOPTS_VALUE && packet->pts == packet->dts;
            check->b_frames += parser->pict_type == AV_PICTURE_TYPE_B;
            if (parser->picture_structure != AV_PICTURE_STRUCTURE_FRAME)
                progressive = 0;
            if (packet->dts == AV_NOPTS_VALUE)
                constant = 0;
            if (previous != AV_NOPTS_VALUE && packet->dts != AV_NOPTS_VALUE) {
                int64_t diff = packet->dts - previous;
                if (!step)
                    step = diff;
                else if (llabs(diff - step) > 1)
                    constant = 0;
            }
            previous = packet->dts;
        }
        av_packet_unref(packet);
    }
    if (ret == AVERROR_EOF)
        ret = 0;
    if (ret < 0)
        goto done;
    i->step = step;
    i->delay = codec->has_b_frames > 0 ? codec->has_b_frames : 2;
    check->anomaly =
        check->sampled >= 16 && check->b_frames > 0 && check->reordered > 0 && check->equal == check->sampled;
    if (check->sampled < 16)
        check->reason = "short_sample";
    else if (!check->anomaly) {
        check->status = "no_issue";
        check->reason = "sample_clear";
    } else if (!progressive || !poc_valid)
        check->reason = "picture_order";
    else if (!constant || step <= 0 || i->frames <= 0 || i->fps.num <= 0 || i->fps.den <= 0)
        check->reason = "clock";
    else if (a && (a->codecpar->codec_id != AV_CODEC_ID_AAC || i->audio_frames <= 0 ||
                   a->codecpar->sample_rate <= 0 || i->audio_samples <= 0 ||
                   i->audio_frames > INT64_MAX / i->audio_samples))
        check->reason = "audio";
    else {
        int64_t span = av_rescale_q(i->frames, av_inv_q(i->fps), AV_TIME_BASE_Q);
        int64_t audio_span = a ? av_rescale_q(i->audio_frames * i->audio_samples,
                                              (AVRational){1, a->codecpar->sample_rate}, AV_TIME_BASE_Q)
                               : span;
        if (llabs(audio_span - span) > 250000)
            check->reason = "duration";
        else {
            check->repairable = 1;
            check->status = "repairable";
            check->reason = "flattened_pts";
        }
    }
done:
    av_packet_free(&packet);
    if (parser)
        av_parser_close(parser);
    avcodec_free_context(&codec);
    return ret;
}
static int inspection_control(void *opaque, double progress) {
    (void)opaque;
    (void)progress;
    return 0;
}

// MP4 edits can shorten an AAC packet inside a track, not just its final packet.
// Accept those edits only when the following DTS continues exactly at the prior
// packet's declared end. Never close a real gap or rewrite an overlapping clock.
// Scan before creating an output: the measured clock also determines video span.
static int inspect_audio_clock(Input *i, char *detail, size_t detail_size) {
    if (i->a < 0)
        return 0;
    AVStream *a = i->f->streams[i->a];
    AVPacket *p = av_packet_alloc();
    if (!p)
        return AVERROR(ENOMEM);
    int ret;
    int64_t count = 0, sum = 0, first = AV_NOPTS_VALUE, previous = AV_NOPTS_VALUE, previous_duration = 0;
    i->short_audio_packets = 0;
    while ((ret = av_read_frame(i->f, p)) >= 0) {
        if (p->stream_index == i->a) {
            int64_t samples = av_rescale_q(p->duration, a->time_base,
                                           (AVRational){1, a->codecpar->sample_rate});
            if (p->dts == AV_NOPTS_VALUE || p->pts != p->dts || samples <= 0 ||
                samples > i->audio_samples + 1 || count >= i->audio_frames) {
                snprintf(detail, detail_size, "invalid AAC packet clock at packet %lld", (long long)count);
                ret = AVERROR_INVALIDDATA;
                break;
            }
            int64_t step = previous == AV_NOPTS_VALUE ? previous_duration :
                av_rescale_q(p->dts - previous, a->time_base,
                             (AVRational){1, a->codecpar->sample_rate});
            if (previous != AV_NOPTS_VALUE && llabs(step - previous_duration) > 1) {
                snprintf(detail, detail_size,
                         "audio clock discontinuity at packet %lld (%.3f s): step=%lld, previous duration=%lld samples",
                         (long long)count, p->dts * av_q2d(a->time_base),
                         (long long)step, (long long)previous_duration);
                ret = AVERROR_INVALIDDATA;
                break;
            }
            if (first == AV_NOPTS_VALUE)
                first = p->dts;
            int64_t relative = av_rescale_q(p->dts - first, a->time_base,
                                            (AVRational){1, a->codecpar->sample_rate});
            if (llabs(relative - sum) > 1) {
                snprintf(detail, detail_size, "cumulative AAC clock drift at packet %lld", (long long)count);
                ret = AVERROR_INVALIDDATA;
                break;
            }
            previous = p->dts;
            previous_duration = samples;
            // Keep the existing complete-frame tail/priming reconciliation.
            // Interior edits retain their actual duration and all packet data.
            if (count == i->audio_frames - 1)
                samples = i->audio_samples;
            else if (samples < i->audio_samples - 1)
                i->short_audio_packets++;
            if (sum > INT64_MAX - samples) {
                ret = AVERROR_INVALIDDATA;
                break;
            }
            sum += samples;
            count++;
        }
        av_packet_unref(p);
    }
    av_packet_free(&p);
    if (ret == AVERROR_EOF && count == i->audio_frames) {
        i->audio_span = av_rescale_q(sum, (AVRational){1, a->codecpar->sample_rate}, AV_TIME_BASE_Q);
        return 0;
    }
    if (ret == AVERROR_EOF) {
        snprintf(detail, detail_size, "AAC packet count changed during B-frame repair");
        return AVERROR_INVALIDDATA;
    }
    return ret;
}
int ob_inspect_bframes(const char *path, int audio_index, char *report, size_t report_size, char *error, size_t error_size) {
    Input input = {0};
    Interrupt intr = {inspection_control, NULL};
    TimingCheck check;
    int ret = open_input(&input, path, audio_index, &intr);
    if (ret >= 0)
        ret = inspect_timing(&input, &check);
    if (ret >= 0)
        snprintf(report, report_size,
                 "{\"status\":\"%s\",\"reason\":\"%s\",\"sampled_frames\":%d,\"b_frames\":%d,\"reordered_"
                 "frames\":%d,\"pts_equals_dts\":%d,\"anomaly\":%s}",
                 check.status, check.reason, check.sampled, check.b_frames, check.reordered, check.equal,
                 check.anomaly ? "true" : "false");
    else
        snprintf(error, error_size, "%s", av_err2str(ret));
    close_input(&input);
    return ret < 0 ? 1 : 0;
}

int ob_direct_concat(int count, const char **paths, const int *audio_indices, const char *destination, int sar_num, int sar_den,
                     int repair_bframes, Control control, void *opaque, char *error, size_t error_size,
                     char *report, size_t report_size) {
    int ret = 0, header = 0, repaired = 0, detected = 0;
    const char *phase = "preflight";
    char clock_detail[384] = "audio clock validation failed";
    Input *inputs = calloc(count, sizeof(*inputs));
    AVFormatContext *out = NULL;
    AVPacket *packet = av_packet_alloc();
    AVCodecContext *codec = NULL;
    AVCodecParserContext *parser = NULL;
    AVBSFContext *aspect_filter = NULL;
    Interrupt intr = {control, opaque};
    AVDictionary *options = NULL;
    AVIOContext *output_io = NULL;
    FileIO output_file = {-1, &intr};
    int64_t total = 0, total_packets = 0, written_v = 0, written_a = 0, short_audio_packets = 0;
    if (!inputs || !packet || count < 1) {
        ret = AVERROR(EINVAL);
        goto done;
    }
    for (int j = 0; j < count; j++) {
        Input *i = &inputs[j];
        if ((ret = open_input(i, paths[j], audio_indices[j], &intr)) < 0)
            goto done;
        AVStream *v = i->f->streams[i->v], *a = i->a >= 0 ? i->f->streams[i->a] : NULL;
        i->fps = v->avg_frame_rate;
        i->frames = v->nb_frames;
        i->audio_frames = a ? a->nb_frames : 0;
        if (v->duration == AV_NOPTS_VALUE || v->duration <= 0) {
            ret = AVERROR(ENOSYS);
            goto done;
        }
        i->span = us(v->duration, v->time_base);
        if (a && a->duration != AV_NOPTS_VALUE && us(a->duration, a->time_base) > i->span)
            i->span = us(a->duration, a->time_base);
        if (j) {
            Input *base = &inputs[0];
            AVCodecParameters *x = base->f->streams[base->v]->codecpar, *y = v->codecpar;
            if (x->codec_id != y->codec_id || x->width != y->width || x->height != y->height ||
                x->extradata_size != y->extradata_size ||
                (x->extradata_size && memcmp(x->extradata, y->extradata, x->extradata_size)) ||
                !same_rational(base->fps, i->fps) || ((base->a >= 0) != (i->a >= 0))) {
                ret = AVERROR(ENOSYS);
                goto done;
            }
            if (a) {
                AVCodecParameters *aa = base->f->streams[base->a]->codecpar;
                if (aa->codec_id != a->codecpar->codec_id || aa->sample_rate != a->codecpar->sample_rate ||
                    av_channel_layout_compare(&aa->ch_layout, &a->codecpar->ch_layout) ||
                    aa->extradata_size != a->codecpar->extradata_size ||
                    (aa->extradata_size &&
                     memcmp(aa->extradata, a->codecpar->extradata, aa->extradata_size))) {
                    ret = AVERROR(ENOSYS);
                    goto done;
                }
            }
        }
        TimingCheck check;
        if ((ret = inspect_timing(i, &check)) < 0)
            goto done;
        detected += check.anomaly;
        i->repair = repair_bframes && check.repairable;
        // A known unsafe pattern must never be silently reported as repaired.
        if (repair_bframes && check.anomaly && !check.repairable) {
            ret = AVERROR_INVALIDDATA;
            goto done;
        }
        if (i->repair) {
            if (a && (a->codecpar->codec_id != AV_CODEC_ID_AAC || i->audio_frames <= 0)) {
                ret = AVERROR(ENOSYS);
                goto done;
            }
            close_input(i);
            if ((ret = open_input(i, paths[j], audio_indices[j], &intr)) < 0)
                goto done;
            v = i->f->streams[i->v];
            a = i->a >= 0 ? i->f->streams[i->a] : NULL;
            if ((ret = inspect_audio_clock(i, clock_detail, sizeof(clock_detail))) < 0) {
                phase = clock_detail;
                goto done;
            }
            short_audio_packets += i->short_audio_packets;
            // Use the verified audio clock to spread tiny source tail differences
            // over the clip, rather than holding one frame at each junction.
            i->span = av_rescale_q(i->frames, av_inv_q(i->fps), AV_TIME_BASE_Q);
            if (a) {
                int64_t ad = i->audio_span;
                // Only reconcile a small tail/priming difference. Larger differences
                // need an explicit edit, not an automatic change of playback speed.
                if (llabs(ad - i->span) > 250000) {
                    ret = AVERROR_INVALIDDATA;
                    goto done;
                }
                if (ad > i->span)
                    i->span = ad;
            }
            repaired++;
        }
        total += i->span;
        total_packets += (i->frames > 0 ? i->frames : (int64_t)(i->span / 1e6 * 60)) +
                         (i->audio_frames > 0 ? i->audio_frames : (a ? (int64_t)(i->span / 1e6 * 50) : 0));
        if (control(opaque, 0)) {
            ret = AVERROR_EXIT;
            goto done;
        }
    }
    phase = "header";
    if ((ret = avformat_alloc_output_context2(&out, NULL, NULL, destination)) < 0 || !out) {
        if (!ret)
            ret = AVERROR(EINVAL);
        goto done;
    }
    out->interrupt_callback = (AVIOInterruptCB){interrupt_io, &intr};
    Input *first = &inputs[0];
    AVStream *sv = first->f->streams[first->v];
    AVStream *ov = avformat_new_stream(out, NULL);
    if (!ov) {
        ret = AVERROR(ENOMEM);
        goto done;
    }
    if ((ret = avcodec_parameters_copy(ov->codecpar, sv->codecpar)) < 0)
        goto done;
    // Container and coded SPS aspect ratios must agree. This changes only
    // codec metadata; coded picture slices remain byte-for-byte unchanged.
    const char *filter_name = sv->codecpar->codec_id == AV_CODEC_ID_H264   ? "h264_metadata"
                              : sv->codecpar->codec_id == AV_CODEC_ID_HEVC ? "hevc_metadata"
                                                                           : NULL;
    if (filter_name) {
        const AVBitStreamFilter *filter = av_bsf_get_by_name(filter_name);
        if (!filter) {
            ret = AVERROR_BSF_NOT_FOUND;
            goto done;
        }
        if ((ret = av_bsf_alloc(filter, &aspect_filter)) < 0)
            goto done;
        if ((ret = avcodec_parameters_copy(aspect_filter->par_in, sv->codecpar)) < 0)
            goto done;
        aspect_filter->time_base_in = AV_TIME_BASE_Q;
        char ratio[64];
        snprintf(ratio, sizeof(ratio), "%d/%d", sar_num, sar_den);
        if ((ret = av_opt_set(aspect_filter->priv_data, "sample_aspect_ratio", ratio, 0)) < 0)
            goto done;
        if ((ret = av_bsf_init(aspect_filter)) < 0)
            goto done;
        if ((ret = avcodec_parameters_copy(ov->codecpar, aspect_filter->par_out)) < 0)
            goto done;
    }
    ov->codecpar->codec_tag = 0;
    ov->time_base = (AVRational){1, 90000};
    ov->sample_aspect_ratio = ov->codecpar->sample_aspect_ratio = (AVRational){sar_num, sar_den};
    av_dict_copy(&ov->metadata, sv->metadata, 0);
    AVStream *oa = NULL;
    if (first->a >= 0) {
        AVStream *sa = first->f->streams[first->a];
        oa = avformat_new_stream(out, NULL);
        if (!oa) {
            ret = AVERROR(ENOMEM);
            goto done;
        }
        if ((ret = avcodec_parameters_copy(oa->codecpar, sa->codecpar)) < 0)
            goto done;
        oa->codecpar->codec_tag = 0;
        oa->time_base = sa->time_base;
        av_dict_copy(&oa->metadata, sa->metadata, 0);
    }
    av_dict_copy(&out->metadata, first->f->metadata, 0);
    int64_t offset = 0;
    for (int j = 0; j < count; j++) {
        Input *i = &inputs[j];
        for (unsigned k = 0; k < i->f->nb_chapters; k++) {
            AVChapter *s = i->f->chapters[k], *d = av_mallocz(sizeof(*d));
            if (!d) {
                ret = AVERROR(ENOMEM);
                goto done;
            }
            d->id = out->nb_chapters;
            d->time_base = AV_TIME_BASE_Q;
            int64_t start = us(s->start, s->time_base), end = us(s->end, s->time_base);
            if (start < 0)
                start = 0;
            if (end > i->span)
                end = i->span;
            if (start >= end) {
                av_free(d);
                continue;
            }
            d->start = offset + start;
            d->end = offset + end;
            av_dict_copy(&d->metadata, s->metadata, 0);
            AVChapter **list = av_realloc_array(out->chapters, out->nb_chapters + 1, sizeof(*list));
            if (!list) {
                av_dict_free(&d->metadata);
                av_free(d);
                ret = AVERROR(ENOMEM);
                goto done;
            }
            out->chapters = list;
            out->chapters[out->nb_chapters++] = d;
        }
        offset += i->span;
    }
    // Reserve bounded MP4 index space instead of rewriting a multi-GB mdat for faststart.
    const int mp4 = !strcmp(out->oformat->name, "mp4") || !strcmp(out->oformat->name, "mov");
    if (mp4) {
        int64_t reserve = 1048576 + total_packets * 40 + out->nb_chapters * 2048;
        if (reserve <= 268435456)
            av_dict_set_int(&options, "moov_size", reserve, 0);
        else
            av_dict_set(&options, "movflags", "+faststart", 0);
        av_dict_set(&options, "use_editlist", "1", 0);
        // FFmpeg 9 derives an LCM movie timescale by default; long chapter
        // samples can then overflow signed 32-bit duration even for normal films.
        av_dict_set(&options, "movie_timescale", "1000", 0);
    }
    if ((ret = file_open(&output_io, &output_file, destination, 1, &intr)) < 0)
        goto done;
    out->pb = output_io;
    out->flags |= AVFMT_FLAG_CUSTOM_IO;
    if ((ret = avformat_write_header(out, &options)) < 0)
        goto done;
    header = 1;
    phase = "packets";
    offset = 0;
    for (int j = 0; j < count; j++) {
        Input *i = &inputs[j];
        close_input(i);
        if ((ret = open_input(i, paths[j], audio_indices[j], &intr)) < 0)
            goto done;
        AVStream *v = i->f->streams[i->v], *a = i->a >= 0 ? i->f->streams[i->a] : NULL;
        int64_t n = 0, an = 0, gop = 0, previous_dts = AV_NOPTS_VALUE;
        int64_t previous_audio_dts = AV_NOPTS_VALUE, previous_audio_duration = 0, audio_samples_written = 0;
        unsigned char *seen = NULL;
        if (i->repair) {
            seen = calloc((size_t)i->frames, 1);
            if (!seen) {
                ret = AVERROR(ENOMEM);
                goto done;
            }
            codec = avcodec_alloc_context3(NULL);
            if (!codec) {
                free(seen);
                ret = AVERROR(ENOMEM);
                goto done;
            }
            if ((ret = avcodec_parameters_to_context(codec, v->codecpar)) < 0) {
                free(seen);
                goto done;
            }
            parser = av_parser_init(AV_CODEC_ID_H264);
            if (!parser) {
                free(seen);
                ret = AVERROR(ENOMEM);
                goto done;
            }
            parser->flags |= PARSER_FLAG_COMPLETE_FRAMES;
        }
        while ((ret = av_read_frame(i->f, packet)) >= 0) {
            int64_t progress = offset;
            if (packet->stream_index == i->v) {
                if (i->repair) {
                    if (packet->pts == AV_NOPTS_VALUE || packet->pts != packet->dts ||
                        (previous_dts != AV_NOPTS_VALUE && llabs(packet->dts - previous_dts - i->step) > 1)) {
                        ret = AVERROR_INVALIDDATA;
                        break;
                    }
                    previous_dts = packet->dts;
                    uint8_t *p;
                    int sz;
                    ret = av_parser_parse2(parser, codec, &p, &sz, packet->data, packet->size, packet->pts,
                                           packet->dts, packet->pos);
                    if (ret < 0)
                        break;
                    if (parser->key_frame == 1 && parser->output_picture_number == 0)
                        gop = n;
                    int64_t display = gop + parser->output_picture_number / 2;
                    if (parser->picture_structure != AV_PICTURE_STRUCTURE_FRAME ||
                        parser->output_picture_number < 0 || parser->output_picture_number % 2 ||
                        display >= i->frames || seen[display]) {
                        ret = AVERROR_INVALIDDATA;
                        break;
                    }
                    seen[display] = 1;
                    packet->pts = offset + av_rescale(display, i->span, i->frames);
                    packet->dts = offset + av_rescale(n - i->delay, i->span, i->frames);
                    packet->duration =
                        av_rescale(display + 1, i->span, i->frames) - av_rescale(display, i->span, i->frames);
                    if (packet->pts < packet->dts) {
                        ret = AVERROR_INVALIDDATA;
                        break;
                    }
                    packet->flags &= ~AV_PKT_FLAG_DISCARD;
                } else {
                    int64_t origin = v->start_time == AV_NOPTS_VALUE ? 0 : v->start_time;
                    if (packet->pts == AV_NOPTS_VALUE || packet->dts == AV_NOPTS_VALUE) {
                        ret = AVERROR_INVALIDDATA;
                        break;
                    }
                    packet->pts = offset + us(packet->pts - origin, v->time_base);
                    packet->dts = offset + us(packet->dts - origin, v->time_base);
                    packet->duration = us(packet->duration, v->time_base);
                }
                if (aspect_filter) {
                    if ((ret = av_bsf_send_packet(aspect_filter, packet)) < 0)
                        break;
                    if ((ret = av_bsf_receive_packet(aspect_filter, packet)) < 0)
                        break;
                }
                progress = packet->pts;
                n++;
                written_v++;
                av_packet_rescale_ts(packet, AV_TIME_BASE_Q, ov->time_base);
                packet->stream_index = 0;
            } else if (a && packet->stream_index == i->a) {
                if (i->repair) {
                    // Revalidate while writing in case the input changed after
                    // preflight. Continuous short packets keep their durations.
                    if (packet->dts == AV_NOPTS_VALUE || packet->pts != packet->dts) {
                        phase = "invalid audio timestamps; B-frame repair stopped";
                        ret = AVERROR_INVALIDDATA;
                        break;
                    }
                    int64_t samples = av_rescale_q(packet->duration, a->time_base,
                                                  (AVRational){1, a->codecpar->sample_rate});
                    int64_t step = previous_audio_dts == AV_NOPTS_VALUE ? previous_audio_duration :
                        av_rescale_q(packet->dts - previous_audio_dts, a->time_base,
                                     (AVRational){1, a->codecpar->sample_rate});
                    if ((previous_audio_dts != AV_NOPTS_VALUE && llabs(step - previous_audio_duration) > 1) ||
                        samples <= 0 || samples > i->audio_samples + 1) {
                        phase = "audio clock changed; B-frame repair stopped";
                        ret = AVERROR_INVALIDDATA;
                        break;
                    }
                    previous_audio_dts = packet->dts;
                    previous_audio_duration = samples;
                    if (an == i->audio_frames - 1)
                        samples = i->audio_samples;
                    packet->pts = packet->dts = us(audio_samples_written, (AVRational){1, a->codecpar->sample_rate});
                    packet->duration = us(samples, (AVRational){1, a->codecpar->sample_rate});
                    audio_samples_written += samples;
                    an++;
                } else {
                    int64_t origin = a->start_time == AV_NOPTS_VALUE ? 0 : a->start_time;
                    if (packet->pts == AV_NOPTS_VALUE || packet->dts == AV_NOPTS_VALUE) {
                        ret = AVERROR_INVALIDDATA;
                        break;
                    }
                    packet->pts = us(packet->pts - origin, a->time_base);
                    packet->dts = us(packet->dts - origin, a->time_base);
                    packet->duration = us(packet->duration, a->time_base);
                    // Per-file AAC priming packets are outside its presentation timeline.
                    if (j && packet->pts < 0) {
                        av_packet_unref(packet);
                        continue;
                    }
                }
                packet->pts += offset;
                packet->dts += offset;
                progress = packet->pts;
                av_packet_rescale_ts(packet, AV_TIME_BASE_Q, oa->time_base);
                packet->stream_index = 1;
                written_a++;
            } else {
                av_packet_unref(packet);
                continue;
            }
            packet->pos = -1;
            ret = av_interleaved_write_frame(out, packet);
            av_packet_unref(packet);
            if (ret < 0)
                break;
            if ((written_a + written_v) % 128 == 0 &&
                control(opaque, fmin(.99, fmax(0, (double)progress / total)))) {
                ret = AVERROR_EXIT;
                break;
            }
        }
        if (ret == AVERROR_EOF)
            ret = 0;
        if (!ret && i->repair && (n != i->frames || (a && an != i->audio_frames)))
            ret = AVERROR_INVALIDDATA;
        if (!ret && i->repair && a &&
            us(audio_samples_written, (AVRational){1, a->codecpar->sample_rate}) != i->audio_span) {
            phase = "audio clock changed after preflight; source may have been modified";
            ret = AVERROR_INVALIDDATA;
        }
        free(seen);
        if (parser) {
            av_parser_close(parser);
            parser = NULL;
        }
        avcodec_free_context(&codec);
        if (ret < 0)
            goto done;
        offset += i->span;
    }
    phase = "trailer";
    if (control(opaque, .99)) {
        ret = AVERROR_EXIT;
        goto done;
    }
    ret = av_write_trailer(out);
    avio_flush(out->pb);
    if (ret >= 0 && out->pb->error < 0)
        ret = out->pb->error;
    if (ret >= 0) {
        snprintf(report, report_size,
                 "{\"route\":\"direct-remux\",\"repaired_timestamp_files\":%d,\"detected_timestamp_files\":%"
                 "d,\"video_packets\":%lld,\"audio_"
                 "packets\":%lld,\"chapters\":%u,\"duration_us\":%lld,\"short_audio_packets\":%lld}",
                 repaired, detected, (long long)written_v, (long long)written_a, out->nb_chapters,
                 (long long)total, (long long)short_audio_packets);
        control(opaque, 1);
    }
done:
    if (ret < 0)
        snprintf(error, error_size, "%s: %s", phase, av_err2str(ret));
    if (parser)
        av_parser_close(parser);
    avcodec_free_context(&codec);
    av_bsf_free(&aspect_filter);
    av_packet_free(&packet);
    av_dict_free(&options);
    if (out)
        avformat_free_context(out);
    file_close(&output_io, &output_file);
    if (inputs) {
        for (int j = 0; j < count; j++)
            close_input(&inputs[j]);
        free(inputs);
    }
    if (ret == AVERROR_EXIT)
        return 3;
    if (ret == AVERROR(ENOSYS) && !header)
        return 2;
    return ret < 0 ? 1 : 0;
}
