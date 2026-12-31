#pragma once
// Synthetic media only. Three unequal segments exercise two pause boundaries.
// Different marker positions expose lost segments, repeats and ordering bugs.
static const int rsPartFrames[] = {30, 21, 39};
static const int rsPulseStart[] = {5, 11, 25};

typedef struct {
    double light[3], energy[3], lightMoment[3], soundMoment[3];
    int frames;
} RSMovieMarkers;

static BOOL rsMeasureMarker(RSMovieMarkers *m, CMSampleBufferRef sample, BOOL video) {
    CMItemCount count = CMSampleBufferGetNumSamples(sample);
    if (!count) return YES;
    double pts = CMTimeGetSeconds(CMSampleBufferGetOutputPresentationTimeStamp(sample));
    if (!isfinite(pts) || pts < -.1 || pts > 3.1) return NO;
    if (video) {
        CVPixelBufferRef frame = CMSampleBufferGetImageBuffer(sample);
        if (!frame || CVPixelBufferGetWidth(frame) != 320 || CVPixelBufferGetHeight(frame) != 180 ||
            CVPixelBufferGetPixelFormatType(frame) != kCVPixelFormatType_32BGRA ||
            CVPixelBufferLockBaseAddress(frame,kCVPixelBufferLock_ReadOnly) != kCVReturnSuccess) return NO;
        const uint8_t *base = CVPixelBufferGetBaseAddress(frame);
        BOOL lit = base && base[90*CVPixelBufferGetBytesPerRow(frame)+160*4+1] > 160;
        CVPixelBufferUnlockBaseAddress(frame,kCVPixelBufferLock_ReadOnly);
        if (!base) return NO;
        ++m->frames;
        if (lit) {
            double t = pts + .5/30.;
            int part = (t < 1.) ? 0 : (t < 1.7) ? 1 : 2;
            m->light[part] += 1;
            m->lightMoment[part] += t;
        }
        return YES;
    }
    const AudioStreamBasicDescription *format =
        CMAudioFormatDescriptionGetStreamBasicDescription(CMSampleBufferGetFormatDescription(sample));
    CMBlockBufferRef block = CMSampleBufferGetDataBuffer(sample);
    if (!format || format->mSampleRate != 48000 || format->mChannelsPerFrame != 1 ||
        format->mFormatID != kAudioFormatLinearPCM || format->mBitsPerChannel != 16 ||
        !block || count < 0 || count > 48000*4 || CMBlockBufferGetDataLength(block) != (size_t)count*2)
        return NO;
    int16_t pcm[1024];
    for (size_t offset=0; offset<(size_t)count; offset+=1024) {
        size_t n = MIN(1024,(size_t)count-offset);
        if (CMBlockBufferCopyDataBytes(block,offset*2,n*2,pcm)) return NO;
        for (size_t i=0; i<n; ++i) {
            // Ignore AAC ringing in the quiet background.
            if (abs(pcm[i]) < 1500) continue;
            double t = pts+(offset+i+.5)/48000.;
            int part = (t < 1.) ? 0 : (t < 1.7) ? 1 : 2;
            double energy = (double)pcm[i]*pcm[i];
            m->energy[part] += energy;
            m->soundMoment[part] += t*energy;
        }
    }
    return YES;
}

static BOOL rsDecodeMarkers(AVURLAsset *asset, BOOL video, RSMovieMarkers *markers) {
    NSArray<AVAssetTrack *> *tracks = [asset tracksWithMediaType:video ? AVMediaTypeVideo : AVMediaTypeAudio];
    if (tracks.count != 1) return NO;
    NSDictionary *settings = video ?
        @{(__bridge NSString *)kCVPixelBufferPixelFormatTypeKey:@(kCVPixelFormatType_32BGRA)} :
        @{AVFormatIDKey:@(kAudioFormatLinearPCM),AVLinearPCMBitDepthKey:@16,
          AVLinearPCMIsFloatKey:@NO,AVLinearPCMIsBigEndianKey:@NO};
    AVAssetReader *reader = [[AVAssetReader alloc] initWithAsset:asset error:NULL];
    AVAssetReaderTrackOutput *out = [AVAssetReaderTrackOutput
        assetReaderTrackOutputWithTrack:tracks.firstObject outputSettings:settings];
    if (![reader canAddOutput:out]) return NO;
    [reader addOutput:out];
    if (![reader startReading]) return NO;
    for (;;) @autoreleasepool {
        CMSampleBufferRef sample = [out copyNextSampleBuffer];
        if (!sample) break;
        BOOL ok = rsMeasureMarker(markers,sample,video);
        CFRelease(sample);
        if (!ok) {
            [reader cancelReading];
            return NO;
        }
    }
    return reader.status == AVAssetReaderStatusCompleted;
}

static BOOL rsAlignedMarkers(RSMovieMarkers m, BOOL report) {
    double start = 0;
    BOOL aligned = m.frames == 90;
    for (int i=0; i<3; ++i) {
        double expected = start + (rsPulseStart[i]+2)/30.;
        double video = m.light[i] ? m.lightMoment[i]/m.light[i] : -1;
        double audio = m.energy[i] ? m.soundMoment[i]/m.energy[i] : -1;
        if (report) fprintf(stderr,
            "RustShot AV sync part %d frames=%d lit=%.0f video=%.6f audio=%.6f skew_ms=%.3f\n",
            i+1,m.frames,m.light[i],video,audio,1000*(audio-video));
        if (m.light[i] != 4 || m.energy[i] < 1e10 || !isfinite(audio) || !isfinite(video) ||
            fabs(video-expected) > 1./30 || fabs(audio-expected) > 1./30 || fabs(audio-video) > 1./30)
            aligned = NO;
        start += rsPartFrames[i]/30.;
    }
    return aligned;
}

int rustshot_movie_sync_test(void) {
    @autoreleasepool {
        NSURL *base = movieTestFolder();
        if (!base) return 1;
        NSURL *target = [base URLByAppendingPathComponent:@"markers.mp4"];
        NSURL *pending = nil;
        NSMutableArray<RSMoviePart *> *parts = [NSMutableArray array];
        @try {
            for (int i=0; i<3; ++i) {
                if (stageMovie(target,&pending)) return 2;
                int status = writeMovieFixture(pending,YES,rsPartFrames[i],rsPulseStart[i]);
                if (status) {
                    fprintf(stderr,"RustShot fixture part %d write status %d\n",i+1,status);
                    return 3;
                }
                RSMoviePart *part = [[RSMoviePart alloc] initWithSealedURL:pending];
                if (!part || !part.unchanged) return 4;
                [parts addObject:part];
                pending = nil;
            }
            BOOL missing = YES;
            if (saveParts(parts,target,NULL,&missing) || missing) return 5;
            [parts removeAllObjects];
            AVURLAsset *joined = [AVURLAsset URLAssetWithURL:target options:nil];
            RSMovieMarkers markers = {0};
            if (!rsDecodeMarkers(joined,YES,&markers)) return 6;
            if (!rsDecodeMarkers(joined,NO,&markers)) return 7;
            if (!rsAlignedMarkers(markers,YES)) return 8;
            // Negative controls. The positions, not just the time ranges,
            // must fail when sound slips or the last pulse disappears.
            RSMovieMarkers late = markers;
            late.soundMoment[1] += .10*late.energy[1];
            if (rsAlignedMarkers(late,NO)) return 9;
            markers.energy[2] = 0;
            if (rsAlignedMarkers(markers,NO)) return 10;
            return 0;
        } @catch (NSException *e) { return 11; }
        @finally {
            discardMovie(pending);
            discardParts(parts);
            unlink(target.fileSystemRepresentation);
            rmdir(base.fileSystemRepresentation);
        }
    }
}

int rustshot_movie_missing_audio_test(void) {
    @autoreleasepool {
        NSURL *base = movieTestFolder();
        if (!base) return 1;
        NSURL *target = [base URLByAppendingPathComponent:@"video-only.mp4"];
        NSURL *pending = nil;
        @try {
            if (stageMovie(target,&pending) || writeSyntheticMovie(pending,NO)) return 2;
            RSMoviePart *part = [[RSMoviePart alloc] initWithSealedURL:pending];
            BOOL missing = NO;
            if (!part || saveParts(@[part],target,NULL,&missing)) return 3;
            pending = nil;
            if (!missing || !hasVideo(target) || movieReadableAudio(target)) return 4;
            return 0;
        } @catch (NSException *e) { return 5; }
        @finally {
            discardMovie(pending);
            unlink(target.fileSystemRepresentation);
            rmdir(base.fileSystemRepresentation);
        }
    }
}
