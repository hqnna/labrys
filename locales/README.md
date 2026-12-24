# Translating Monolith

Monolith's interface text lives in this folder, one folder per language:

```
locales/
  en-US/monolith.ftl   English: every message, and the reference for all others
  de-DE/monolith.ftl   German
  ja-JP/monolith.ftl   Japanese
  ...
```

The files use [Project Fluent](https://projectfluent.org/) (`.ftl`). They are built into the app,
so after changing anything you rebuild Monolith (`cargo build -p monolith`) to see it.

Most messages come from the Modrinth App's translations on
[Crowdin](https://translate.modrinth.com) and keep its message IDs (`app.library.title` there is
`app-library-title` here). Messages that only Monolith has start with `monolith-`.

## Adding a language

1. Make a folder named after the language's [BCP 47](https://www.rfc-editor.org/info/bcp47) code,
   such as `locales/eo/` or `locales/pt-BR/`.
2. Create `monolith.ftl` in it, starting with the language's name written in that language:

   ```ftl
   language-name = Esperanto
   ```

3. Copy messages from `en-US/monolith.ftl` and translate them. You don't have to translate
   everything: any message the file doesn't have is shown in English.
4. Rebuild. The language now appears in **Settings → Language**, with the share of messages it
   translates.

No Rust code changes are needed. To remove a language, delete its folder and rebuild.

## Changing a translation

Find the message by its ID in the language's file and edit the text after `=`. If the message isn't
there yet, copy it from `en-US/monolith.ftl`. Keep the ID exactly as it is.

To change English, edit `en-US/monolith.ftl`. English is never written in the Rust code; the code
only refers to message IDs, and the build fails if it uses an ID that `en-US` doesn't have.

## How messages look

A plain message:

```ftl
app-library-title = Library
```

Long text can continue on indented lines:

```ftl
app-settings-sandbox-disable-description =
    If someone online or a mod asks you to disable the sandbox, they may be trying
    to gain access to your personal data.
```

### Variables

Variables are written `{ $name }`. Keep their names; move them wherever your language needs them.
Numbers are formatted for the language automatically (`1,234` in English, `1.234` in German).

```ftl
app-instance-shared-instance-already-installed-body =
    Diese geteilte Instanz ist bereits als <bold>{ $instanceName }</bold> installiert.
```

Only use variables that the English message uses.

### Plurals

Pick the text by a number's plural category. The categories are your language's, from
[CLDR](https://www.unicode.org/cldr/charts/latest/supplemental/language_plural_rules.html):
English has `one` and `other`, Russian `one`, `few`, `many` and `other`, Japanese only `other`.
The variant marked `*` is the default and must be there.

```ftl
creation-flow-button-import-instances =
    { $count ->
        [one] { $count } Instanz
       *[other] { $count } Instanzen
    } importieren
```

A number in brackets matches exactly that number, before the categories are checked:

```ftl
    { $count ->
        [0] Keine Mods
        [one] { $count } Mod
       *[other] { $count } Mods
    }
```

Ordinals ("1st", "2nd") select on `NUMBER($n, type: "ordinal")`, and a few messages that count
"you and N others" use `OFFSET($count, by: 1)`, which subtracts 1 before choosing the category.
Keep these as they are in English.

### Other choices

The same syntax chooses by a word, such as a type:

```ftl
    { $type ->
        [mod] Mod
       *[other] Projekt
    }
```

### Markup

Some messages contain tags such as `<bold>…</bold>`, `<link>…</link>` or `<support>…</support>`.
The app styles or links the text between them. Translate the text inside, keep the tags with their
exact names, and place them where they belong in your sentence. Tags like `<br/>` stand alone.

### Special characters

- `{` and `}` start a placeable. To show them literally, write `{"{"}` and `{"}"}`.
- Spaces at the very start or end of a message are dropped. To keep them, write `{" "}`.
- A line can't start with `[`, `*` or `.`. Write `{"["}` and so on instead.
- `#` starts a comment when it begins a line.

## Testing

1. Rebuild and start Monolith.
2. Open **Settings → Language** and pick your language. The whole app switches at once.
3. Run the checks, which parse every file and compare its IDs and variables with English:

   ```sh
   cargo test -p monolith i18n
   ```

If a file has a syntax error, the test names the file and the line.
