/* One in-flight framebuffer page. Decode/TDE may fill its own portrait buffer
 * while this thread waits for the page latch; framebuffer reuse waits for it. */
#include <pthread.h>
static pthread_t present_thread;
static pthread_mutex_t present_mutex=PTHREAD_MUTEX_INITIALIZER;
static pthread_cond_t present_condition;
static int present_started,present_pending,present_closing,present_error;
static double present_target;
static int present_wait(double target) {
    struct timespec deadline={(time_t)target,(long)((target-(time_t)target)*1e9)};
    int rc=pthread_cond_timedwait(&present_condition,&present_mutex,&deadline);
    return rc!=0 && rc!=ETIMEDOUT;
}
static void *present_run(void *unused) {
    (void)unused;
    pthread_mutex_lock(&present_mutex);
    while(!present_closing) {
        while(!present_pending && !present_closing) {
            if(pthread_cond_wait(&present_condition,&present_mutex)) {
                present_error=present_closing=1;break;
            }
        }
        double mark=seconds();
        while(!present_closing && seconds()<present_target) {
            if(present_wait(present_target))present_error=present_closing=1;
        }
        if(present_closing)break;
        presentation_wait_seconds+=seconds()-mark;
        pthread_mutex_unlock(&present_mutex);
        mark=seconds();
        int failed=replay_fb_present();
        framebuffer_pan_seconds+=seconds()-mark;
        if(!failed) {
            displayed++;
            double late=seconds()-present_target;if(late>max_late)max_late=late;
        }
        pthread_mutex_lock(&present_mutex);
        if(failed)present_error=present_closing=1;
        present_pending=0;
        pthread_cond_broadcast(&present_condition);
    }
    pthread_cond_broadcast(&present_condition);
    pthread_mutex_unlock(&present_mutex);
    return NULL;
}
static int replay_present_open(void) {
    pthread_condattr_t attr;
    if(pthread_condattr_init(&attr))return 1;
    int bad=pthread_condattr_setclock(&attr,CLOCK_MONOTONIC);
    if(!bad)bad=pthread_cond_init(&present_condition,&attr);
    pthread_condattr_destroy(&attr);
    if(bad)return 1;
    present_pending=present_closing=present_error=0;
    if(pthread_create(&present_thread,NULL,present_run,NULL)) {
        pthread_cond_destroy(&present_condition);return 1;
    }
    present_started=1;return 0;
}
static int replay_present_submit(const uint16_t *pixels,double target) {
    pthread_mutex_lock(&present_mutex);
    while(present_pending && !present_error && !stopped) {
        if(present_wait(seconds()+.02))present_error=1;
    }
    int bad=present_error || present_closing || stopped;
    if(!bad) {
        double mark=seconds();replay_fb_prepare(pixels);
        framebuffer_copy_seconds+=seconds()-mark;
        present_target=target;present_pending=1;
        pthread_cond_signal(&present_condition);
    }
    pthread_mutex_unlock(&present_mutex);return bad;
}
static int replay_present_close(int cancel) {
    if(!present_started)return 0;
    pthread_mutex_lock(&present_mutex);
    while(present_pending && !present_error && !cancel && !stopped) {
        if(present_wait(seconds()+.02))present_error=1;
    }
    present_closing=1;pthread_cond_broadcast(&present_condition);
    pthread_mutex_unlock(&present_mutex);
    int bad=pthread_join(present_thread,NULL)!=0;
    present_started=0;
    bad|=pthread_cond_destroy(&present_condition)!=0;
    return bad || present_error;
}
