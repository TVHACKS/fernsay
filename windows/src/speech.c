// The speech library's config is a large C struct, so C fills it in and Rust sees three small functions.
#include <stdio.h>
#include <string.h>
#include "c-api.h"

const void *fernsay_speech_open(const char *dir, int threads) {
  char enc[1024], dec[1024], join[1024], tok[1024];
  if (strlen(dir) > 960) return NULL;
  snprintf(enc, sizeof enc, "%s/encoder.int8.onnx", dir);
  snprintf(dec, sizeof dec, "%s/decoder.int8.onnx", dir);
  snprintf(join, sizeof join, "%s/joiner.int8.onnx", dir);
  snprintf(tok, sizeof tok, "%s/tokens.txt", dir);
  SherpaOnnxOfflineRecognizerConfig c;
  memset(&c, 0, sizeof c);
  c.feat_config.sample_rate = 16000;
  c.feat_config.feature_dim = 80;
  c.model_config.transducer.encoder = enc;
  c.model_config.transducer.decoder = dec;
  c.model_config.transducer.joiner = join;
  c.model_config.tokens = tok;
  c.model_config.num_threads = threads;
  c.model_config.provider = "cpu";
  c.model_config.model_type = "nemo_transducer";
  c.decoding_method = "greedy_search";
  return SherpaOnnxCreateOfflineRecognizer(&c);
}

// Returns the text length, or -1 when it failed or the text did not fit.
int fernsay_speech_text(const void *rec, const float *samples, int n, int rate, char *out, int cap) {
  int len = -1;
  const SherpaOnnxOfflineStream *s = SherpaOnnxCreateOfflineStream(rec);
  if (!s) return -1;
  SherpaOnnxAcceptWaveformOffline(s, rate, samples, n);
  SherpaOnnxDecodeOfflineStream(rec, s);
  const SherpaOnnxOfflineRecognizerResult *r = SherpaOnnxGetOfflineStreamResult(s);
  if (r && r->text && strlen(r->text) < (size_t)cap) {
    len = (int)strlen(r->text);
    memcpy(out, r->text, len + 1);
  }
  if (r) SherpaOnnxDestroyOfflineRecognizerResult(r);
  SherpaOnnxDestroyOfflineStream(s);
  return len;
}

void fernsay_speech_close(const void *rec) { SherpaOnnxDestroyOfflineRecognizer(rec); }
