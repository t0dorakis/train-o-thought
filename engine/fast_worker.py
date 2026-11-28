"""Run the managed raw-completion server with lossless BPE boundaries."""
from mlx_lm import server, tokenizer_utils


class RawBPEDetokenizer(tokenizer_utils.BPEStreamingDetokenizer):
    def _maybe_trim_space(self, current_text):
        # Byte-level BPE encodes this space in the token. It belongs to the
        # suffix, not to the prompt; mid-word and punctuation tokens don't
        # have it. Keep MLX's byte buffering and change only the trim.
        return current_text


def main():
    # MLX-LM 0.32.2 chooses this class from tokenizer.json. This override is
    # process-local; SentencePiece (Gemma) and borrowed servers are untouched.
    tokenizer_utils.BPEStreamingDetokenizer = RawBPEDetokenizer
    server.main()


if __name__ == "__main__":
    main()
