# This file is loaded as the initial .zshenv only for an opted-in R-Term PTY.
# Restore the user's environment before sourcing their own .zshenv. From there
# zsh itself reads the remaining startup files and logout file as usual.
if [[ ${_RTERM_ZSH_PREVIOUS_ZDOTDIR_SET-} == 1 ]]; then
  export ZDOTDIR=${_RTERM_ZSH_PREVIOUS_ZDOTDIR-}
else
  unset ZDOTDIR
fi
builtin unset _RTERM_ZSH_PREVIOUS_ZDOTDIR_SET _RTERM_ZSH_PREVIOUS_ZDOTDIR

if [[ -o rcs ]]; then
  if [[ -r ${ZDOTDIR-${HOME-}}/.zshenv || -r ${ZDOTDIR-${HOME-}}/.zshenv.zwc ]]; then
    builtin source "${ZDOTDIR-${HOME-}}/.zshenv"
  fi
fi

if [[ -o interactive && -o rcs && ${RTERM_ZSH_SYNTAX_HIGHLIGHT-1} != 0 && -n ${_RTERM_ZSH_HIGHLIGHTER-} ]]; then
  builtin autoload -Uz add-zsh-hook
  function __rterm_zsh_highlight_once() {
    \add-zsh-hook -d precmd __rterm_zsh_highlight_once
    if [[ ${RTERM_ZSH_SYNTAX_HIGHLIGHT-1} != 0 && -o interactive && -o rcs && -o zle && -r ${_RTERM_ZSH_HIGHLIGHTER-} ]] &&
       (( ! ${+functions[_zsh_highlight]} && ! ${+FAST_HIGHLIGHT_VERSION} )); then
      builtin typeset -gA ZSH_HIGHLIGHT_STYLES
      (( ${+ZSH_HIGHLIGHT_STYLES[single-hyphen-option]} )) || ZSH_HIGHLIGHT_STYLES[single-hyphen-option]='fg=cyan'
      (( ${+ZSH_HIGHLIGHT_STYLES[double-hyphen-option]} )) || ZSH_HIGHLIGHT_STYLES[double-hyphen-option]='fg=cyan'
      (( ${+ZSH_HIGHLIGHT_STYLES[commandseparator]} )) || ZSH_HIGHLIGHT_STYLES[commandseparator]='fg=magenta'
      builtin source "$_RTERM_ZSH_HIGHLIGHTER"
    fi
    builtin unset _RTERM_ZSH_HIGHLIGHTER
    builtin unfunction __rterm_zsh_highlight_once
    return 0
  }
  \add-zsh-hook precmd __rterm_zsh_highlight_once
else
  builtin unset _RTERM_ZSH_HIGHLIGHTER
fi
