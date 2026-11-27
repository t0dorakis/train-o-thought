"""Fake Inkling child. Assert the wire requests against the old engine's exact prompts."""
import json
import sys
import time

SLOW_PROMPT = (
    "<|message_system|><|content_text|>You are a ghost-writer inside a text editor. Continue the writer's text exactly "
    "where it stops, in the same voice, language and style. Write only the next words.<|end_message|>"
    "<|message_system|><|content_text|>Thinking effort level: 0<|end_message|>"
    "<|message_user|><|content_text|>Here are examples of how I write:\n\nÄpfel.\n\n* * *\n\nÜberall."
    "\n\nContinue my text in this voice.<|end_message|>"
    "<|message_model|><|content_text|>Am Morgen"
)
FAST_PROMPT = (
    "<|message_system|><|content_text|>You are a ghost-writer inside a text editor. Continue the writer's text exactly "
    "where it stops, in the same voice, language and style. Write only the next words.<|end_message|>"
    "<|message_system|><|content_text|>Thinking effort level: 0<|end_message|>"
    "<|message_user|><|content_text|>Continue my text.<|end_message|>"
    "<|message_model|><|content_text|>Am Morgen"
)
METAPHOR_PROMPT = (
    "<|message_system|><|content_text|>You help a writer find fresh figurative language. "
    "Answer with exactly three alternatives for the bracketed word or phrase: short metaphors or vivid images "
    "that fit the sentence grammatically and keep the writer's tone. One per line, no numbering, "
    "no quotes, no explanation, each at most four words.<|end_message|>"
    "<|message_system|><|content_text|>Thinking effort level: 0<|end_message|>"
    "<|message_user|><|content_text|>ein [Fluss] aus Licht!<|end_message|>"
    "<|message_model|><|content_text|>"
)


def send(**fields):
    print(json.dumps(fields), flush=True)


send(ready=True)
for line in sys.stdin:
    request = json.loads(line)
    prompt = request['prompt']
    budget = request['max_tokens']
    assert request == dict(op='generate', prompt=prompt, max_tokens=budget, temperature=0.7 if budget == 40 else 0.0)
    if prompt == 'hang':
        time.sleep(60)
    elif prompt == 'invalid':
        print('not a JSON frame', flush=True)
    elif prompt == 'oversize':
        print('x' * (256 * 1024), flush=True)
    elif prompt == 'eof':
        sys.exit(0)
    elif prompt == 'error':
        send(error='test error')
    elif prompt == 'reuse':
        send(text='raw\ncontinued<|end_message|>ignored', generation_tokens=3)
    elif budget == 48 and prompt in (SLOW_PROMPT, FAST_PROMPT):
        send(text=' kam Licht.\nDann Regen! Und Schnee.<|end_message|>ignore', generation_tokens=29)
    elif budget == 12 and prompt == FAST_PROMPT:
        send(text=' ging es weit\nignore<|end_message|>', generation_tokens=12)
    elif budget == 40 and prompt == METAPHOR_PROMPT:
        send(text='  1. “erste Flamme”,\r\n• die Brücke\n- this line is far too long for our menu\n٣) Lichtpfad.\n4) nicht zeigen<|end_message|>ignore', generation_tokens=40)
    else:
        raise AssertionError('unexpected prompt or budget')
