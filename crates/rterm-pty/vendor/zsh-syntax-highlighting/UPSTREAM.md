# zsh-syntax-highlighting

Upstream is https://github.com/zsh-users/zsh-syntax-highlighting, tag `0.8.0`,
commit `db085e4661f6aafd24e5acb5b2e17e4dd5dddf3e`. The project is distributed
under the BSD 3-Clause license in `COPYING.md`.

The retained upstream files are `.version`, `.revision-hash`, `COPYING.md`,
`zsh-syntax-highlighting.zsh`, and the following runtime highlighters.

- `highlighters/brackets/brackets-highlighter.zsh`
- `highlighters/cursor/cursor-highlighter.zsh`
- `highlighters/line/line-highlighter.zsh`
- `highlighters/main/main-highlighter.zsh`
- `highlighters/pattern/pattern-highlighter.zsh`
- `highlighters/regexp/regexp-highlighter.zsh`
- `highlighters/root/root-highlighter.zsh`

All retained files match their Git blobs. Git archives expand the
`export-subst` placeholder in `.revision-hash`; this copy preserves the
original blob. Upstream tests and documentation are omitted.

To verify an update, inspect the new tag and compare every retained file with
its Git blob. From this directory, run the following for the version above.

```sh
rterm_upstream_dir="$(mktemp -d)"
git clone --depth 1 --branch 0.8.0 https://github.com/zsh-users/zsh-syntax-highlighting.git "$rterm_upstream_dir"
test "$(git -C "$rterm_upstream_dir" rev-parse HEAD)" = db085e4661f6aafd24e5acb5b2e17e4dd5dddf3e
for file in .version .revision-hash COPYING.md zsh-syntax-highlighting.zsh highlighters/*/*-highlighter.zsh; do
  git -C "$rterm_upstream_dir" show "HEAD:$file" | cmp - "$file" || exit 1
done
for script in zsh-syntax-highlighting.zsh highlighters/*/*-highlighter.zsh; do
  zsh -n "$script" || exit 1
done
```
