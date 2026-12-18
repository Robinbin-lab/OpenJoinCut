// Direct packet remux for local macOS builds. No decoder or encoder is opened.
// The narrowly detected broken-CFR AVC case reconstructs presentation order
// from libavcodec's H.264 parser, retaining every coded video/audio packet.
#include "timing_plan.h"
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
    int v, a, repair, delay, audio_samples, head_boundary, compatible;
    int64_t span, frames, audio_frames, step, audio_span, short_audio_packets;
    int64_t first_video_dts, head_step, audio_first_dts;
    int64_t origin, video_shift, audio_end, extended_audio_packets, audio_gaps;
    AVRational fps;
    OTFrame *clock;
    int64_t clock_count, clock_capacity, decode_preroll, hidden_packets, flat_groups, valid_groups;
    int use_plan, clock_changes;
    int check_prefix, prefix_len;
    OTFrame prefix[16];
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
    int64_t previous_display = -1, gop = 0, step = 0, displays[128];
    int64_t timestamps[128], durations[128];
    int first_flags = 0;
    i->head_boundary = 0;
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
            timestamps[n] = packet->dts;
            durations[n] = packet->duration;
            if (!n)
                first_flags = packet->flags;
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
            if (i->check_prefix && n<16) {
                i->prefix[n]=(OTFrame){.pts=packet->pts,.dts=packet->dts,.duration=packet->duration,
                    .pos=packet->pos,.display=display,.flags=((packet->flags&AV_PKT_FLAG_KEY)?OT_KEY:0) |
                    ((packet->flags&(AV_PKT_FLAG_DISCARD|AV_PKT_FLAG_CORRUPT))?OT_DISCARD:0)};
            }
            check->reordered += previous_display >= 0 && display < previous_display;
            previous_display = display;
            check->sampled++;
            check->equal += packet->pts != AV_NOPTS_VALUE && packet->pts == packet->dts;
            check->b_frames += parser->pict_type == AV_PICTURE_TYPE_B;
            if (parser->picture_structure != AV_PICTURE_STRUCTURE_FRAME)
                progressive = 0;
            if (packet->dts == AV_NOPTS_VALUE)
                constant = 0;
        }
        av_packet_unref(packet);
    }
    if (ret == AVERROR_EOF)
        ret = 0;
    if (ret < 0)
        goto done;
    i->delay = codec->has_b_frames > 0 ? codec->has_b_frames : 2;
    // Learn the steady clock after the first packet, not from a potentially
    // edited first sample. Only a bounded, negative-preroll MP4-style head is
    // allowed to differ. The whole-file pass below rechecks every packet.
    if (check->sampled >= 3 && timestamps[1] != AV_NOPTS_VALUE && timestamps[2] != AV_NOPTS_VALUE)
        step = timestamps[2] - timestamps[1];
    if (step <= 0)
        constant = 0;
    for (int n = 1; n < check->sampled; n++) {
        if (timestamps[n] == AV_NOPTS_VALUE || timestamps[n - 1] == AV_NOPTS_VALUE) {
            constant = 0;
            continue;
        }
        int64_t diff = timestamps[n] - timestamps[n - 1];
        if (llabs(diff - step) <= 1)
            continue;
        if (n == 1 && step > 0 && step <= INT64_MAX / (i->delay + 2) &&
            diff > 0 && diff <= 2 * step && llabs(diff - durations[0]) <= 1 &&
            timestamps[0] < 0 && timestamps[0] >= -(i->delay + 1) * step &&
            timestamps[1] <= 0 && v->start_time == 0 && (first_flags & AV_PKT_FLAG_DISCARD) &&
            llabs(timestamps[0] + diff + (i->delay - 1) * step) <= 1) {
            i->head_boundary = 1;
            i->first_video_dts = timestamps[0];
            i->head_step = diff;
        } else
            constant = 0;
    }
    i->step = step;
    if (check->sampled)
        i->first_video_dts = timestamps[0];
    check->anomaly =
        check->sampled >= 16 && check->b_frames > 0 && check->reordered > 0 && check->equal == check->sampled;
    if (i->check_prefix && !check->anomaly && progressive && poc_valid && check->b_frames &&
        check->reordered && check->sampled>=16 && v->start_time==i->prefix[0].pts &&
        (i->prefix_len=ot_head_rotation(i->prefix,16))>0) {
        check->anomaly=check->repairable=1;
        check->status="repairable";
        check->reason="head_pts_rotation";
    } else if (check->sampled < 16)
        check->reason = "short_sample";
    else if (!check->anomaly) {
        check->status = "no_issue";
        check->reason = "sample_clear";
    } else if (!progressive || !poc_valid)
        check->reason = "picture_order";
    else if (!constant || step <= 0 || (!i->compatible && i->frames <= 0) || i->fps.num <= 0 || i->fps.den <= 0 ||
             (i->head_boundary && i->frames > INT64_MAX / step))
        check->reason = "clock";
    else if (!i->compatible && a && (a->codecpar->codec_id != AV_CODEC_ID_AAC || i->audio_frames <= 0 ||
                   a->codecpar->sample_rate <= 0 || i->audio_samples <= 0 ||
                   i->audio_frames > INT64_MAX / i->audio_samples))
        check->reason = "audio";
    else {
        int64_t span = i->head_boundary ? us(i->frames * step, v->time_base)
                                        : av_rescale_q(i->frames, av_inv_q(i->fps), AV_TIME_BASE_Q);
        int64_t audio_span = a ? av_rescale_q(i->audio_frames * i->audio_samples,
                                              (AVRational){1, a->codecpar->sample_rate}, AV_TIME_BASE_Q)
                               : span;
        if (!i->compatible && llabs(audio_span - span) > 250000)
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

static int valid_head_video_packet(const Input *i, const AVPacket *p, int64_t n) {
    if (n < 0 || n >= i->frames || p->pts == AV_NOPTS_VALUE || p->pts != p->dts)
        return 0;
    int64_t expected = n ? i->first_video_dts + i->head_step + (n - 1) * i->step
                         : i->first_video_dts;
    int64_t duration = n ? i->step : i->head_step;
    return llabs(p->dts - expected) <= 1 && llabs(p->duration - duration) <= 1;
}

// MP4 edits can shorten an AAC packet inside a track, not just its final packet.
// Accept those edits only when the following DTS continues exactly at the prior
// packet's declared end. Never close a real gap or rewrite an overlapping clock.
// Scan before creating an output: the measured clock also determines video span.
static int inspect_audio_clock(Input *i, char *detail, size_t detail_size) {
    if (i->a < 0 && !i->head_boundary)
        return 0;
    AVStream *a = i->a >= 0 ? i->f->streams[i->a] : NULL;
    AVPacket *p = av_packet_alloc();
    if (!p)
        return AVERROR(ENOMEM);
    int ret;
    int64_t count = 0, video_count = 0, sum = 0, first = AV_NOPTS_VALUE, previous = AV_NOPTS_VALUE, previous_duration = 0;
    i->short_audio_packets = 0;
    while ((ret = av_read_frame(i->f, p)) >= 0) {
        if (i->head_boundary && p->stream_index == i->v) {
            if (!valid_head_video_packet(i, p, video_count)) {
                snprintf(detail, detail_size, "video clock changed after edited first packet at packet %lld", (long long)video_count);
                ret = AVERROR_INVALIDDATA;
                break;
            }
            video_count++;
        }
        if (a && p->stream_index == i->a) {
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
            if (count == i->audio_frames - 1 && !i->head_boundary)
                samples = i->audio_samples;
            else if (count < i->audio_frames - 1 && samples < i->audio_samples - 1)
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
    if (ret == AVERROR_EOF && i->head_boundary && video_count != i->frames) {
        snprintf(detail, detail_size, "video packet count changed during head-boundary repair");
        return AVERROR_INVALIDDATA;
    }
    if (ret == AVERROR_EOF && (!a || count == i->audio_frames)) {
        i->audio_span = a ? av_rescale_q(sum, (AVRational){1, a->codecpar->sample_rate}, AV_TIME_BASE_Q) : 0;
        i->audio_first_dts = a ? first : 0;
        return 0;
    }
    if (ret == AVERROR_EOF) {
        snprintf(detail, detail_size, "AAC packet count changed during B-frame repair");
        return AVERROR_INVALIDDATA;
    }
    return ret;
}
int ob_inspect_bframes(const char *path, int audio_index, char *report, size_t report_size, char *error, size_t error_size) {
    // Video inspection must not reject a separately valid audio encoding/clock.
    Input input = {.compatible = 1, .check_prefix = audio_index == -3};
    Interrupt intr = {inspection_control, NULL};
    TimingCheck check;
    int ret = open_input(&input, path, audio_index, &intr);
    if (ret >= 0)
        ret = inspect_timing(&input, &check);
    if (ret >= 0)
        snprintf(report, report_size,
                 "{\"status\":\"%s\",\"reason\":\"%s\",\"sampled_frames\":%d,\"b_frames\":%d,\"reordered_"
                 "frames\":%d,\"pts_equals_dts\":%d,\"anomaly\":%s,\"head_boundary\":%s}",
                 check.status, check.reason, check.sampled, check.b_frames, check.reordered, check.equal,
                 check.anomaly ? "true" : "false", check.repairable && input.head_boundary ? "true" : "false");
    else
        snprintf(error, error_size, "%s", av_err2str(ret));
    close_input(&input);
    return ret < 0 ? 1 : 0;
}

// Compatibility mode keeps the two presentation timelines independent. A coded
// audio frame's sample count is not its container presentation duration. Accept
// declared holds/gaps without closing them; reject ambiguous overlaps/resets.
// No output exists until this full-file scan has completed.
static int inspect_compatible_clock(Input *i, char *detail, size_t size, const char **kind) {
    AVStream *v = i->f->streams[i->v], *a = i->a >= 0 ? i->f->streams[i->a] : NULL;
    AVPacket *p = av_packet_alloc();
    if (!p) return AVERROR(ENOMEM);
    int ret;
    int64_t vn = 0, an = 0, previous = AV_NOPTS_VALUE, previous_end = AV_NOPTS_VALUE;
    AVCodecContext *codec=avcodec_alloc_context3(NULL);
    AVCodecParserContext *parser=av_parser_init(AV_CODEC_ID_H264);
    int64_t gop=0;
    if(!codec||!parser){ret=AVERROR(ENOMEM);goto clock_done;}
    if((ret=avcodec_parameters_to_context(codec,v->codecpar))<0)goto clock_done;
    parser->flags|=PARSER_FLAG_COMPLETE_FRAMES;
    i->audio_end = INT64_MIN;
    while ((ret = av_read_frame(i->f, p)) >= 0) {
        if (p->stream_index == i->v) {
            if(i->frames>0 && vn>=i->frames){*kind="source_changed";ret=AVERROR_INVALIDDATA;break;}
            OTFrame row={.pts=p->pts,.dts=p->dts,.duration=p->duration,.pos=p->pos,
                .flags=((p->flags&AV_PKT_FLAG_DISCARD)?OT_DISCARD:0)|((p->flags&AV_PKT_FLAG_KEY)?OT_KEY:0)};
            if(!ot_clock(vn?&i->clock[vn-1]:NULL,&row,vn,v->time_base.num,v->time_base.den,detail,size)){
                *kind="video_timing";ret=AVERROR_INVALIDDATA;break;
            }
            uint8_t *data;int data_size;
            if((ret=av_parser_parse2(parser,codec,&data,&data_size,p->data,p->size,p->pts,p->dts,p->pos))<0){*kind="video_timing";ot_error(detail,size,"H264 parser rejected packet",vn,&row,AV_NOPTS_VALUE,v->time_base.num,v->time_base.den);break;}
            if(parser->key_frame==1&&parser->output_picture_number==0){
                if(vn){int flat=0;if(!ot_gop(i->clock,gop,vn,v->time_base.num,v->time_base.den,&flat,&i->hidden_packets,detail,size)){*kind="video_timing";ret=AVERROR_INVALIDDATA;break;}if(flat)i->flat_groups++;else i->valid_groups++;}
                gop=vn;
            }else if(!vn){*kind="video_timing";ret=AVERROR_INVALIDDATA;snprintf(detail,size,"original video preflight: missing closed GOP at packet=0 pos=%lld time_base=%d/%d",(long long)p->pos,v->time_base.num,v->time_base.den);break;}
            if(parser->picture_structure!=AV_PICTURE_STRUCTURE_FRAME||parser->output_picture_number<0||parser->output_picture_number%2){*kind="video_timing";ot_error(detail,size,"unsupported picture structure/POC",vn,&row,AV_NOPTS_VALUE,v->time_base.num,v->time_base.den);ret=AVERROR_INVALIDDATA;break;}
            if(parser->key_frame==1&&parser->output_picture_number==0)row.flags|=OT_KEY;else row.flags&=~OT_KEY;
            row.display=gop+parser->output_picture_number/2;
            if(vn&&av_sat_sub64(av_sat_sub64(row.dts,i->clock[vn-1].dts),i->step)!=0&&!(vn==1&&i->head_boundary))i->clock_changes=1;
            if(vn==i->clock_capacity){
                int64_t cap=i->clock_capacity?i->clock_capacity*2:1024;
                if(cap>8000000){*kind="video_timing";ret=AVERROR(ENOMEM);snprintf(detail,size,"repair metadata limit at packet=%lld",(long long)vn);break;}
                OTFrame *next=av_realloc_array(i->clock,cap,sizeof(*next));if(!next){ret=AVERROR(ENOMEM);break;}i->clock=next;i->clock_capacity=cap;
            }
            i->clock[vn]=row;i->clock_count=vn+1;
            vn++;
        } else if (a && p->stream_index == i->a) {
            if (p->dts == AV_NOPTS_VALUE || p->pts != p->dts ||
                (previous != AV_NOPTS_VALUE && p->dts <= previous)) {
                *kind = "audio_ambiguous";
                snprintf(detail, size, "audio timestamps reset/overlap at packet %lld; original sync is ambiguous", (long long)an);
                ret = AVERROR_INVALIDDATA; break;
            }
            if (p->duration <= 0 || p->pts > INT64_MAX - p->duration) {
                *kind = "audio_timing";
                snprintf(detail, size, "audio duration unavailable at packet %lld (%.3f s)", (long long)an, p->pts * av_q2d(a->time_base));
                ret = AVERROR_INVALIDDATA; break;
            }
            if (previous_end != AV_NOPTS_VALUE && p->dts < previous_end - 1) {
                *kind = "audio_ambiguous";
                snprintf(detail, size, "overlapping audio presentation intervals at packet %lld (%.3f s)", (long long)an, p->pts * av_q2d(a->time_base));
                ret = AVERROR_INVALIDDATA; break;
            }
            if (previous_end != AV_NOPTS_VALUE && p->dts > previous_end + 1) i->audio_gaps++;
            if (i->audio_samples > 0 && a->codecpar->sample_rate > 0) {
                int64_t samples = av_rescale_q(p->duration, a->time_base, (AVRational){1, a->codecpar->sample_rate});
                if (samples > i->audio_samples + 1) i->extended_audio_packets++;
                else if (samples < i->audio_samples - 1) i->short_audio_packets++;
            }
            previous = p->dts; previous_end = p->pts + p->duration;
            if (previous_end > i->audio_end) i->audio_end = previous_end;
            an++;
        }
        av_packet_unref(p);
    }
    if(ret==AVERROR_EOF&&vn){int flat=0;if(!ot_gop(i->clock,gop,vn,v->time_base.num,v->time_base.den,&flat,&i->hidden_packets,detail,size)){*kind="video_timing";ret=AVERROR_INVALIDDATA;}else if(flat)i->flat_groups++;else i->valid_groups++;}
clock_done:
    if(parser)av_parser_close(parser);avcodec_free_context(&codec);
    av_packet_free(&p);
    if (ret != AVERROR_EOF) return ret;
    // Some audio containers count PCM samples in nb_frames, not AVPackets.
    // The measured packet count is authoritative and rechecked while writing.
    if (!vn || (i->frames > 0 && vn != i->frames) || (a && !an)) {
        *kind = "source_changed";
        snprintf(detail, size, "media packet count changed or is incomplete during preflight");
        return AVERROR_INVALIDDATA;
    }
    i->frames = vn; i->audio_frames = an;
    i->use_plan=i->valid_groups>0||i->clock_changes;
    if(i->use_plan){
        int64_t last_end=INT64_MIN;
        for(int64_t n=0;n<vn;n++){
            OTFrame *row=&i->clock[n];
            int64_t need=av_sat_sub64(row->dts,row->out_pts);if(need>i->decode_preroll)i->decode_preroll=need;
        }
        // GOPs must keep disjoint original presentation intervals. No resets,
        // closing pauses, or inventing a new CFR clock at a segment boundary.
        for(int64_t begin=0;begin<vn;){
            int64_t end=begin+1;while(end<vn&&!(i->clock[end].flags&OT_KEY))end++;
            int64_t low=INT64_MAX,high=INT64_MIN;
            for(int64_t n=begin;n<end;n++)if(!(i->clock[n].flags&OT_DISCARD)){
                if(i->clock[n].out_pts<low)low=i->clock[n].out_pts;
                if(i->clock[n].out_pts+i->clock[n].out_duration>high)high=i->clock[n].out_pts+i->clock[n].out_duration;
            }
            if(low!=INT64_MAX&&last_end!=INT64_MIN&&low<last_end-1){*kind="video_timing";ot_error(detail,size,"presentation reset/overlap across GOPs",begin,&i->clock[begin],last_end,v->time_base.num,v->time_base.den);return AVERROR_INVALIDDATA;}
            if(high!=INT64_MIN)last_end=high;begin=end;
        }
        i->span=0;
        for(int64_t n=0;n<vn;n++){
            OTFrame *row=&i->clock[n];
            if(row->dts<INT64_MIN+i->decode_preroll){*kind="video_timing";return AVERROR_INVALIDDATA;}
            if(!(row->flags&OT_DISCARD)){int64_t end=us(row->out_pts+row->out_duration,v->time_base)-i->origin;if(end>i->span)i->span=end;}
        }
    }

    if (a && i->audio_samples>0 && a->codecpar->sample_rate>0 && previous_end!=AV_NOPTS_VALUE) {
        int64_t tail=av_rescale_q(previous_end-previous,a->time_base,(AVRational){1,a->codecpar->sample_rate});
        if (tail<i->audio_samples-1 && i->short_audio_packets>0) i->short_audio_packets--;
    }
    if(!i->use_plan)i->span = i->video_shift + us(vn*i->step,v->time_base);
    if (a && i->audio_end != INT64_MIN) {
        int64_t end = us(i->audio_end, a->time_base) - i->origin;
        if (end > i->span) i->span = end;
    }
    return 0;
}

int ob_direct_concat(int count, const char **paths, const int *audio_indices, const char *destination, int sar_num, int sar_den,
                     int repair_bframes, Control control, void *opaque, char *error, size_t error_size,
                     char *report, size_t report_size) {
    const unsigned int hvc1 = MKTAG('h', 'v', 'c', '1');
    int preserve_hvc1 = 1;
    int ret = 0, header = 0, repaired = 0, detected = 0, source_index = -1;
    const char *phase = "preflight";
    const char *failure_kind = "io";
    char clock_detail[384] = "timing context unavailable (unknown)";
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
    int64_t extended_audio_packets = 0, audio_gaps = 0;
    if (!inputs || !packet || count < 1) {
        ret = AVERROR(EINVAL);
        goto done;
    }
    for (int j = 0; j < count; j++) {
        source_index = j;
        Input *i = &inputs[j];
        i->compatible = !!(repair_bframes & 2);
        i->check_prefix = repair_bframes == 6 && count == 1;
        if ((ret = open_input(i, paths[j], audio_indices[j], &intr)) < 0)
            goto done;
        AVStream *v = i->f->streams[i->v], *a = i->a >= 0 ? i->f->streams[i->a] : NULL;
        const AVCodecParameters *video = v->codecpar;
        preserve_hvc1 &= video->codec_id == AV_CODEC_ID_HEVC && video->codec_tag == hvc1 &&
                         video->extradata_size >= 23 && video->extradata[0] == 1;
        i->fps = v->avg_frame_rate;
        i->frames = v->nb_frames;
        i->audio_frames = a ? a->nb_frames : 0;
        if ((v->duration == AV_NOPTS_VALUE || v->duration <= 0) && !(i->compatible && (repair_bframes & 1))) {
            ret = AVERROR(ENOSYS);
            goto done;
        }
        i->span = us(v->duration, v->time_base);
        if (a && a->duration != AV_NOPTS_VALUE && us(a->duration, a->time_base) > i->span)
            i->span = us(a->duration, a->time_base);
        if (i->compatible) {
            int64_t vs = v->start_time == AV_NOPTS_VALUE ? 0 : us(v->start_time, v->time_base);
            int64_t as = !a || a->start_time == AV_NOPTS_VALUE ? vs : us(a->start_time, a->time_base);
            i->origin = as < vs ? as : vs;
            i->video_shift = vs - i->origin;
            i->span = i->video_shift + (v->duration == AV_NOPTS_VALUE ? 0 : us(v->duration, v->time_base));
            if (a && a->duration != AV_NOPTS_VALUE && as - i->origin + us(a->duration, a->time_base) > i->span)
                i->span = as - i->origin + us(a->duration, a->time_base);
        }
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
        if (repair_bframes & 4) {
            if (!i->prefix_len || i->frames<=0 || v->time_base.num!=1 ||
                v->time_base.den>1000000 || (a && (a->time_base.num!=1 || a->time_base.den>1000000))) {
                failure_kind="video_timing"; phase="head presentation slots unavailable or changed";
                ret=AVERROR_INVALIDDATA; goto done;
            }
            // Keep both streams on the source epoch. Only the verified head changes.
            i->origin=0;
            repaired++;
        }
        detected += check.anomaly;
        i->repair = (repair_bframes & 1) && check.repairable;
        // A known unsafe pattern must never be silently reported as repaired.
        if ((repair_bframes & 1) && check.anomaly && !check.repairable) {
            failure_kind = !strcmp(check.reason, "audio") || !strcmp(check.reason, "duration") ? "audio_timing" : "video_timing";
            phase = !strcmp(failure_kind, "audio_timing") ? "audio timeline requires compatibility handling" : "unsupported video presentation clock";
            ret = AVERROR_INVALIDDATA;
            goto done;
        }
        if (i->repair) {
            // Each edited head needs its own container priming/trim metadata.
            // The Rust orchestration repairs such inputs individually before
            // joining; do not overlap their negative AAC preroll here.
            if (i->head_boundary && count != 1) {
                phase = "edited heads require per-clip lossless preparation";
                ret = AVERROR(ENOSYS);
                goto done;
            }
            if (!i->compatible && a && (a->codecpar->codec_id != AV_CODEC_ID_AAC || i->audio_frames <= 0)) {
                ret = AVERROR(ENOSYS);
                goto done;
            }
            close_input(i);
            if ((ret = open_input(i, paths[j], audio_indices[j], &intr)) < 0)
                goto done;
            v = i->f->streams[i->v];
            a = i->a >= 0 ? i->f->streams[i->a] : NULL;
            if ((ret = i->compatible ? inspect_compatible_clock(i, clock_detail, sizeof(clock_detail), &failure_kind)
                                     : inspect_audio_clock(i, clock_detail, sizeof(clock_detail))) < 0) {
                phase = clock_detail;
                if (!i->compatible && ret == AVERROR_INVALIDDATA)
                    failure_kind = !strncmp(clock_detail,"video ",6) ? "video_timing" : "audio_timing";
                goto done;
            }
            short_audio_packets += i->short_audio_packets;
            extended_audio_packets += i->extended_audio_packets;
            audio_gaps += i->audio_gaps;
            // Use the verified audio clock to spread tiny source tail differences
            // over the clip, rather than holding one frame at each junction.
            if (!i->compatible) {
            i->span = i->head_boundary ? us(i->frames * i->step, v->time_base)
                                       : av_rescale_q(i->frames, av_inv_q(i->fps), AV_TIME_BASE_Q);
            if (a) {
                int64_t ad = i->audio_span + (i->head_boundary ? us(i->audio_first_dts, a->time_base) : 0);
                // Only reconcile a small tail/priming difference. Larger differences
                // need an explicit edit, not an automatic change of playback speed.
                if (llabs(ad - i->span) > 250000) {
                    ret = AVERROR_INVALIDDATA;
                    goto done;
                }
                if (ad > i->span)
                    i->span = ad;
            }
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
    if (filter_name && !first->prefix_len) {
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
    // The preflight already compares the complete decoder configuration across inputs.
    // Keep the sample entry only when every copied stream was already hvc1.
    int has_iso_sample_entry = !strcmp(out->oformat->name, "mp4") || !strcmp(out->oformat->name, "mov");
    ov->codecpar->codec_tag = preserve_hvc1 && has_iso_sample_entry ? hvc1 : 0;
    ov->time_base = (AVRational){1, 90000};
    if (first->compatible || (first->repair && first->head_boundary))
        ov->time_base = sv->time_base;
    if (first->compatible && av_q2d(sv->time_base)>av_q2d(av_inv_q(first->fps))/50.)
        ov->time_base=av_inv_q(first->fps);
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
        source_index = j;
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
            if (!av_dict_get(d->metadata,"title",NULL,0) && (ret=av_dict_set(&d->metadata,"title","",0))<0) {av_dict_free(&d->metadata);av_free(d);goto done;}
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
        // Preserve sample-accurate edit-list tails in compatibility mode.
        // A millisecond movie clock can silently trim e.g. 32 AAC samples.
        AVStream *audio = first->a >= 0 ? first->f->streams[first->a] : NULL;
        av_dict_set_int(&options, "movie_timescale", first->compatible && audio && audio->codecpar->sample_rate > 0
                        ? audio->codecpar->sample_rate : 1000, 0);
    }
    if ((ret = file_open(&output_io, &output_file, destination, 1, &intr)) < 0)
        goto done;
    out->pb = output_io;
    out->flags |= AVFMT_FLAG_CUSTOM_IO;
    if ((ret = avformat_write_header(out, &options)) < 0) {
        if (ret == AVERROR(EINVAL) || ret == AVERROR_PATCHWELCOME || ret == AVERROR_INVALIDDATA || ret == AVERROR_EXPERIMENTAL)
            failure_kind = "container";
        goto done;
    }
    header = 1;
    phase = "packets";
    offset = 0;
    for (int j = 0; j < count; j++) {
        source_index = j;
        Input *i = &inputs[j];
        close_input(i);
        if ((ret = open_input(i, paths[j], audio_indices[j], &intr)) < 0)
            goto done;
        AVStream *v = i->f->streams[i->v], *a = i->a >= 0 ? i->f->streams[i->a] : NULL;
        int64_t n = 0, an = 0, gop = 0, previous_dts = AV_NOPTS_VALUE;
        int64_t previous_audio_dts = AV_NOPTS_VALUE, previous_audio_duration = 0, audio_samples_written = 0;
        int64_t written_audio_end = INT64_MIN;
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
            if ((packet->stream_index == i->v || packet->stream_index == i->a) && (packet->flags & AV_PKT_FLAG_CORRUPT)) {
                phase = "input packet flagged corrupt (original/intermediate attribution belongs to caller)";
                failure_kind = "input_corrupt"; ret = AVERROR_INVALIDDATA; break;
            }
            int64_t progress = offset;
            if (packet->stream_index == i->v) {
                if (i->repair) {
                    int plan_matches=i->use_plan && n<i->clock_count && packet->pts==i->clock[n].pts && packet->dts==i->clock[n].dts && packet->duration==i->clock[n].duration && packet->pos==i->clock[n].pos;
                    if ((i->use_plan && !plan_matches) || (!i->use_plan && (packet->pts == AV_NOPTS_VALUE || packet->pts != packet->dts ||
                        (i->head_boundary ? !valid_head_video_packet(i, packet, n) :
                         (previous_dts != AV_NOPTS_VALUE && llabs(packet->dts - previous_dts - i->step) > 1))))) {
                        failure_kind = "video_timing";
                        OTFrame actual={.pts=packet->pts,.dts=packet->dts,.duration=packet->duration,.pos=packet->pos};
                        ot_error(clock_detail,sizeof(clock_detail),"clock changed after preflight",n,&actual,i->use_plan&&n<i->clock_count?i->clock[n].dts:AV_NOPTS_VALUE,v->time_base.num,v->time_base.den);
                        phase = clock_detail;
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
                        failure_kind = "video_timing"; phase = "picture order is incomplete or ambiguous";
                        ret = AVERROR_INVALIDDATA;
                        break;
                    }
                    seen[display] = 1;
                    if(i->use_plan){
                        if(display!=i->clock[n].display){failure_kind="source_changed";phase="picture order changed after preflight";ret=AVERROR_INVALIDDATA;break;}
                        packet->pts=offset+us(i->clock[n].out_pts,v->time_base)-i->origin;
                        packet->dts=offset+us(i->clock[n].dts-i->decode_preroll,v->time_base)-i->origin;
                        packet->duration=us(i->clock[n].out_duration,v->time_base);
                    } else if (i->compatible || i->head_boundary) {
                        // Normalize only the decode-only first-sample extension.
                        // POC provides the visible frame order on the steady
                        // source clock. Audio retains its original edit/preroll
                        // timestamps; neither stream is stretched to fit the other.
                        packet->pts = offset + i->video_shift + us(display*i->step,v->time_base);
                        packet->dts = offset + i->video_shift + us((n-i->delay)*i->step,v->time_base);
                        packet->duration = us((display+1)*i->step,v->time_base)-us(display*i->step,v->time_base);
                    } else {
                        packet->pts = offset + av_rescale(display, i->span, i->frames);
                        packet->dts = offset + av_rescale(n - i->delay, i->span, i->frames);
                        packet->duration =
                            av_rescale(display + 1, i->span, i->frames) - av_rescale(display, i->span, i->frames);
                    }
                    if (packet->pts < packet->dts) {
                        ret = AVERROR_INVALIDDATA;
                        break;
                    }
                    if(!i->use_plan)packet->flags &= ~AV_PKT_FLAG_DISCARD;
                } else {
                    if (n<i->prefix_len) {
                        OTFrame *row=&i->prefix[n];
                        if (packet->pts!=row->pts || packet->dts!=row->dts ||
                            packet->duration!=row->duration || packet->pos!=row->pos ||
                            (packet->flags&AV_PKT_FLAG_DISCARD)) {
                            failure_kind="source_changed"; phase="head changed during repair";
                            ret=AVERROR_INVALIDDATA; break;
                        }
                        packet->pts=row->out_pts;
                    }
                    int64_t origin = v->start_time == AV_NOPTS_VALUE ? 0 : v->start_time;
                    if (packet->pts == AV_NOPTS_VALUE || packet->dts == AV_NOPTS_VALUE) {
                        ret = AVERROR_INVALIDDATA;
                        break;
                    }
                    packet->pts = offset + (i->compatible ? us(packet->pts, v->time_base) - i->origin : us(packet->pts - origin, v->time_base));
                    packet->dts = offset + (i->compatible ? us(packet->dts, v->time_base) - i->origin : us(packet->dts - origin, v->time_base));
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
                    if (i->compatible) {
                        if (packet->dts == AV_NOPTS_VALUE || packet->pts != packet->dts || packet->duration <= 0 ||
                            (previous_audio_dts != AV_NOPTS_VALUE && packet->dts <= previous_audio_dts) ||
                            (previous_audio_dts != AV_NOPTS_VALUE && packet->dts < previous_audio_dts + previous_audio_duration - 1)) {
                            failure_kind = "source_changed";
                            phase = "audio timeline changed after preflight";
                            ret = AVERROR_INVALIDDATA; break;
                        }
                        previous_audio_dts = packet->dts; previous_audio_duration = packet->duration;
                        written_audio_end = packet->pts + packet->duration;
                        packet->pts = us(packet->pts, a->time_base) - i->origin;
                        packet->dts = us(packet->dts, a->time_base) - i->origin;
                        packet->duration = us(packet->duration, a->time_base);
                        an++;
                    } else {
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
                    if (an == i->audio_frames - 1 && !i->head_boundary)
                        samples = i->audio_samples;
                    if (i->head_boundary) {
                        packet->pts = packet->dts = us(packet->dts, a->time_base);
                    } else
                        packet->pts = packet->dts = us(audio_samples_written, (AVRational){1, a->codecpar->sample_rate});
                    packet->duration = us(samples, (AVRational){1, a->codecpar->sample_rate});
                    audio_samples_written += samples;
                    an++;
                    }
                } else {
                    int64_t origin = a->start_time == AV_NOPTS_VALUE ? 0 : a->start_time;
                    if (packet->pts == AV_NOPTS_VALUE || packet->dts == AV_NOPTS_VALUE) {
                        ret = AVERROR_INVALIDDATA;
                        break;
                    }
                    packet->pts = i->compatible ? us(packet->pts, a->time_base) - i->origin : us(packet->pts - origin, a->time_base);
                    packet->dts = i->compatible ? us(packet->dts, a->time_base) - i->origin : us(packet->dts - origin, a->time_base);
                    packet->duration = us(packet->duration, a->time_base);
                    // Per-file AAC priming packets are outside its presentation timeline.
                    if (j && packet->pts < 0 && packet->pts + packet->duration > 0) {
                        // A packet straddling the clip's edit boundary contains
                        // audible samples. Dropping it would lose audio; keeping
                        // it verbatim would overlap the preceding clip. MP4
                        // cannot represent a new per-packet decoder trim here.
                        failure_kind = "audio_timing";
                        phase = "partially trimmed audio preroll at join requires audio compatibility encoding";
                        ret = AVERROR_INVALIDDATA; break;
                    }
                    if (j && packet->pts + packet->duration <= 0) {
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
        if (!ret && i->prefix_len && (n != i->frames || (a && i->audio_frames>0 && written_a!=i->audio_frames))) {
            failure_kind="source_changed"; phase="packet count changed during head repair"; ret=AVERROR_INVALIDDATA;
        }
        if (!ret && i->repair && (n != i->frames || (a && an != i->audio_frames)))
            ret = AVERROR_INVALIDDATA;
        if (!ret && i->repair && i->compatible && a && written_audio_end != i->audio_end) {
            failure_kind = "source_changed"; phase = "audio timeline changed after preflight"; ret = AVERROR_INVALIDDATA;
        }
        if (!ret && i->repair && !i->compatible && a &&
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
        char samples[1024]="null";
        if(first->use_plan&&first->clock_count){
            int64_t mid=0;while(mid+1<first->clock_count&&first->clock[mid].pts==first->clock[mid].dts)mid++;
            const int64_t indexes[3]={0,mid,first->clock_count-1};size_t used=0;
            used+=snprintf(samples+used,sizeof(samples)-used,"[");
            for(int k=0;k<3;k++){
                int64_t n=indexes[k];OTFrame *r=&first->clock[n];
                used+=snprintf(samples+used,sizeof(samples)-used,"%s{\"packet\":%lld,\"pos\":%lld,\"pts\":%lld,\"dts\":%lld,\"duration\":%lld,\"expected_dts\":%lld,\"output_pts\":%lld,\"output_dts\":%lld}",k?",":"",(long long)n,(long long)r->pos,(long long)r->pts,(long long)r->dts,(long long)r->duration,(long long)(n?first->clock[n-1].dts+first->clock[n-1].duration:r->dts),(long long)r->out_pts,(long long)(r->dts-first->decode_preroll));
            }
            snprintf(samples+used,sizeof(samples)-used,"]");
        }
        snprintf(report, report_size,
                 "{\"route\":\"direct-remux\",\"repaired_timestamp_files\":%d,\"detected_timestamp_files\":%"
                 "d,\"video_packets\":%lld,\"audio_"
                 "packets\":%lld,\"chapters\":%u,\"duration_us\":%lld,\"short_audio_packets\":%lld,\"head_boundary_files\":%d,\"audio_timeline_preserved\":%s,\"extended_audio_packets\":%lld,\"audio_gaps\":%lld,\"default_visible_slots\":%s,\"hidden_packets\":%lld,\"flat_gops\":%lld,\"valid_pts_gops\":%lld,\"decode_preroll_ticks\":%lld,\"video_time_base\":\"%d/%d\",\"clock_samples\":%s}",
                 repaired, detected, (long long)written_v, (long long)written_a, out->nb_chapters,
                 (long long)total, (long long)short_audio_packets, count == 1 && first->repair && first->head_boundary,
                 first->compatible ? "true" : "false", (long long)extended_audio_packets, (long long)audio_gaps, first->use_plan?"true":"false",(long long)first->hidden_packets,(long long)first->flat_groups,(long long)first->valid_groups,(long long)first->decode_preroll,first->f->streams[first->v]->time_base.num,first->f->streams[first->v]->time_base.den,samples);
        control(opaque, 1);
    }
done:
    if (ret < 0) {
        snprintf(error, error_size, "source_index=%d stage=native_repair; %s: %s", source_index, phase, av_err2str(ret));
        snprintf(report, report_size, "{\"failure_kind\":\"%s\",\"source_index\":%d,\"stage\":\"native_repair\"}", failure_kind, source_index);
    }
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
            {close_input(&inputs[j]);av_freep(&inputs[j].clock);}
        free(inputs);
    }
    if (ret == AVERROR_EXIT)
        return 3;
    if (ret == AVERROR(ENOSYS) && !header)
        return 2;
    return ret < 0 ? 1 : 0;
}
