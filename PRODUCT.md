# Train of Thought: Product

Status: draft for discussion.

**Who.** One writer: me. I write in my own voice and want to get better at it. A second user may be my father, who already writes with a local tab completion model. Nobody else matters for now.

**Problem.** AI tools make text cheap. Chat models write in a generic voice. Writing in my own style is now the hard part. So is finding that style and making it better.

**Outcome.** I write faster and I still sound like me. Over time I can see my style and decide how to improve it.

**Three laws.**

1. **My voice wins.** A suggestion that sounds generic is a bad suggestion, even when it is correct. The app learns from my writing, not from the average of the internet.
2. **I stay the author.** The app suggests a few words at a time. I accept with Tab or keep typing. The app never writes whole paragraphs on its own.
3. **My text stays on my Mac.** The model runs locally. No text, draft, or training data goes to a cloud service.

**Core loop.**

1. **Write.** I type in a calm, plain editor.
2. **Complete.** A grey suggestion appears after a short pause. Tab accepts it. Typing ignores it.
3. **Learn.** The app learns from what I wrote, from what I accepted, and from what I rejected.
4. **Reflect.** Later, the app shows me patterns in my style. Examples are favourite words, sentence length, and habits I may want to drop.

**Constraints.**

- Mac with Apple silicon only. My machine is an M4 Max with 36 GB of memory.
- Suggestions must feel instant. The target is under 300 ms until the first word appears.
- New stack on purpose. I avoid frameworks that are older than about five months. Today that means Rune for the app and Inkling 2 Mini for the model.
- Plain files. My texts live as Markdown files in a folder I choose. I can leave the app at any time.

**Train of Thought is not.**

- Not a chat assistant and not a "write this for me" tool.
- Not a cloud product and not a team product.
- Not a grammar checker. Other tools do that well.

**Answers so far (2026-11-27).**

- Language: mostly English, sometimes German. English quality comes first. German must still work.
- My own writing: I have enough to learn from. I will collect it later.
- Baseline: my father uses Cotypist. It runs Gemma 4 E2B or E4B locally and completes text in every app.
- Two speeds: a fast model makes the instant Tab suggestions. A slower, better model writes a longer suggestion when I press a key.
- Success bar: today I have no good tool for writing in my own voice. The app succeeds if I prefer writing with it over two things: writing alone, and letting a chat model generate the text.

**Open questions.**

- What do I write most: essays, fiction, notes, or work text?
- Which key asks for the slower suggestion, and how long should that suggestion be?
