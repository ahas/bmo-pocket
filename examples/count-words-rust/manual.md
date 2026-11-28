# example/count_words_rust

Counts the words and the characters of a text.

## Arguments

- `text` (required): the text to count.

A word is a piece of the text between whitespace, so `"one two  three"` holds three. A character is a Unicode code
point, so an accented letter written as one code point counts once.

```
bmo use example/count_words_rust --json '{"text": "one two  three"}'
```

Answer: the object `{"words": <count>, "characters": <count>}`, and the same object as JSON text.

## Refusals

An answer with `isError: true` is a refusal; its text says why.

| Refusal | What to do |
|---|---|
| `arguments-misfit` | The input does not fit the schema; call again with `text` as a string and no other argument. |
| `ERROR: this executable holds no entry <name>` | The call named another entry; call `example/count_words_rust`. |
