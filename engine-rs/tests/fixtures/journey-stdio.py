#!/usr/bin/env python3
"""Stand in for either managed stdio child during the editor journey."""
import json
import re
import sys

print('{"ready":true}', flush=True)
for line in sys.stdin:
    body = json.loads(line)
    if body['op'] == 'generate':
        if body['max_tokens'] == 40:
            reply = {'text': '1. carried by the tide\n2. a quiet current\n3. threading the dusk'}
        else:
            reply = {'text': ' beside the water. The light faded.<|end_message|>'}
        reply['generation_tokens'] = 10
    elif body['op'] == 'candidates':
        reply = {'candidates': [['strolling', -0.2], ['moving', -0.8], ['going', -1.2]]}
    else:
        assert body['op'] == 'score'
        text = body['text'].encode()
        reply = {'tokens': [[m.start(), m.end(), -2] for m in re.finditer(rb'\w+', text)]}
    print(json.dumps(reply), flush=True)
