/* Timestamp-only rules shared with retained-evidence tests. No rate inference. */
#ifndef OJC_TIMING_PLAN_H
#define OJC_TIMING_PLAN_H
#include <stdint.h>
#include <inttypes.h>
#include <stdlib.h>
#include <stdio.h>
#include <limits.h>
typedef struct { int64_t pts,dts,duration,pos,display,out_pts,out_duration; int flags; } OTFrame;
enum { OT_DISCARD=1, OT_KEY=2 };
static int ot_error(char *s,size_t size,const char *why,int64_t n,const OTFrame *p,int64_t expected,int tn,int td){
    char pts[32]="unknown",dts[32]="unknown",want[32]="unknown";
    if(p->pts!=INT64_MIN)snprintf(pts,sizeof(pts),"%"PRId64,p->pts);
    if(p->dts!=INT64_MIN)snprintf(dts,sizeof(dts),"%"PRId64,p->dts);
    if(expected!=INT64_MIN)snprintf(want,sizeof(want),"%"PRId64,expected);
    snprintf(s,size,"original video preflight: %s; packet=%"PRId64" pos=%"PRId64" pts=%s dts=%s duration=%"PRId64" expected=%s time_base=%d/%d",why,n,p->pos,pts,dts,p->duration,want,tn,td);return 0;
}
static int ot_clock(const OTFrame *prev,const OTFrame *p,int64_t n,int tn,int td,char *s,size_t size){
    if(p->pts==INT64_MIN||p->dts==INT64_MIN||p->duration<=0||p->dts>INT64_MAX-p->duration||p->pts>INT64_MAX-p->duration)
        return ot_error(s,size,"missing/overflowing clock",n,p,INT64_MIN,tn,td);
    if(prev){
        int64_t expected=prev->dts+prev->duration;
        if(p->dts<=prev->dts || p->dts<expected-1)
            return ot_error(s,size,"decode clock reset/overlap",n,p,expected,tn,td);
    }
    return 1;
}
/* Validate a complete closed GOP; preserve already valid PTS, otherwise assign
   its original visible presentation slots in POC order. Hidden preroll stays hidden. */
static int ot_gop(OTFrame *p,int64_t start,int64_t end,int tn,int td,int *flat,int64_t *hidden,char *s,size_t size){
    int64_t len=end-start,*order=malloc((size_t)len*sizeof(*order)),*slots=malloc((size_t)len*sizeof(*slots));
    if(!order||!slots){free(order);free(slots);return ot_error(s,size,"metadata allocation",start,&p[start],0,tn,td);}
    for(int64_t k=0;k<len;k++)order[k]=-1;
    *flat=1;int64_t ns=0;
    for(int64_t n=start;n<end;n++){
        int64_t rank=p[n].display-start;
        if(rank<0||rank>=len||order[rank]>=0){free(order);free(slots);return ot_error(s,size,"incomplete/duplicate picture order",n,&p[n],start,tn,td);}
        order[rank]=n;if(p[n].pts!=p[n].dts)*flat=0;
        if(p[n].flags&OT_DISCARD){
            if(p[n].pts>=0){free(order);free(slots);return ot_error(s,size,"unrepresented positive edit/discard",n,&p[n],0,tn,td);}
            (*hidden)++;
        }else slots[ns++]=n;
    }
    int64_t slot=0,previous=INT64_MIN,previous_end=INT64_MIN;
    for(int64_t k=0;k<len;k++){
        int64_t n=order[k];
        p[n].out_pts=p[n].pts;p[n].out_duration=p[n].duration;
        if(p[n].flags&OT_DISCARD)continue;
        if(*flat){OTFrame *q=&p[slots[slot++]];p[n].out_pts=q->pts;p[n].out_duration=q->duration;}
        if(previous!=INT64_MIN&&(p[n].out_pts<=previous||p[n].out_pts<previous_end-1)){
            free(order);free(slots);return ot_error(s,size,"ambiguous mixed GOP presentation order",n,&p[n],previous_end,tn,td);
        }
        previous=p[n].out_pts;previous_end=previous+p[n].out_duration;
    }
    free(order);free(slots);return 1;
}
// Narrow AVC head case: one forward anchor carries the first B slot,
// all intervening B pictures carry the next slot. No rate inference: the
// exact same distinct presentation slots are reassigned by picture order.
// The next picture must be a continuous boundary, not an edit or reset.
static int ot_head_rotation(OTFrame *p, int count) {
    if (count < 16 || p[0].display != 0 || !(p[0].flags & OT_KEY) ||
        p[1].display < 2 || p[1].display > 12 || p[0].pts < 0) return 0;
    int last = (int)p[1].display;
    int order[13];
    for (int k=0; k<=last; k++) order[k]=-1;
    int64_t step = p[0].duration;
    if (step < 3 || step > INT32_MAX) return 0;
    for (int n=0; n<=last; n++) {
        int64_t rank=p[n].display;
        if (rank<0 || rank>last || order[rank]>=0 || p[n].flags&OT_DISCARD ||
            (n && (p[n].flags&OT_KEY)) || p[n].dts==INT64_MIN ||
            p[n].pts<0 || p[n].pts>INT64_MAX-step-1 ||
            p[n].duration<step-1 || p[n].duration>step+1) return 0;
        if (n && (p[n-1].dts>INT64_MAX-step-1 ||
            p[n].dts<p[n-1].dts+step-1 || p[n].dts>p[n-1].dts+step+1)) return 0;
        order[rank]=n;
    }
    int64_t prev=p[0].pts;
    for (int k=1; k<=last; k++) {
        int64_t next=p[order[k==1 ? last : k-1]].pts;
        if (next<prev+step-1 || next>prev+step+1 || next<p[order[k]].dts) return 0;
        p[order[k]].out_pts=next;
        prev=next;
    }
    int boundary=0;
    for (int n=last+1; n<count; n++) {
        if (p[n].pts<=prev || p[n].display<=last || (p[n].flags&OT_DISCARD)) return 0;
        if (p[n].display==last+1 && p[n].pts>=prev+step-1 && p[n].pts<=prev+step+1) boundary++;
    }
    p[0].out_pts=p[0].pts;
    return boundary==1 ? last+1 : 0;
}
#endif
