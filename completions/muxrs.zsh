#compdef muxrs

autoload -U is-at-least

_muxrs() {
    typeset -A opt_args
    typeset -a _arguments_options
    local ret=1

    if is-at-least 5.2; then
        _arguments_options=(-s -S -C)
    else
        _arguments_options=(-s -C)
    fi

    local context curcontext="$curcontext" state line
    _arguments "${_arguments_options[@]}" : \
'-c+[Path to a specific configuration file (muxrs.json)]:CONFIG:_default' \
'--config=[Path to a specific configuration file (muxrs.json)]:CONFIG:_default' \
'--backend=[Backend to use\: "tmux" (default) or "herdr"]:BACKEND:_default' \
'--if-exists=[What to do when a workspace with the configured name already exists]:IF_EXISTS:((reuse\:"Reuse the existing workspace without changing its contents"
fail\:"Return an error instead of reusing the workspace"
replace\:"Destroy the existing workspace and recreate it"
prompt\:"Ask whether to replace an existing workspace, defaulting to reuse"
reconcile\:"Update the existing workspace to match the plan"))' \
'--completions=[Generate shell completions and exit]:COMPLETIONS:_default' \
'-g[Disable git mode (default\: git mode is enabled)]' \
'--no-git[Disable git mode (default\: git mode is enabled)]' \
'-d[Enable debug logging (shows INFO-level messages)]' \
'--debug[Enable debug logging (shows INFO-level messages)]' \
'-f[Disable fallback to the default config in XDG_CONFIG_HOME]' \
'--no-fallback[Disable fallback to the default config in XDG_CONFIG_HOME]' \
'-a[Don'\''t attach to the tmux session after creation]' \
'--no-attach[Don'\''t attach to the tmux session after creation]' \
'-v[Verify config file validity without creating a session]' \
'--verify[Verify config file validity without creating a session]' \
'-p[Populate a config file with default values]' \
'--populate[Populate a config file with default values]' \
'--print-schema[Print the JSON Schema for muxrs.json and exit. (hidden — use \`muxrs --print-schema > muxrs-schema.json\`)]' \
'-h[Print help (see more with '\''--help'\'')]' \
'--help[Print help (see more with '\''--help'\'')]' \
'-V[Print version]' \
'--version[Print version]' \
'::path -- Working directory path:_default' \
&& ret=0
}

(( $+functions[_muxrs_commands] )) ||
_muxrs_commands() {
    local commands; commands=()
    _describe -t commands 'muxrs commands' commands "$@"
}

if [ "$funcstack[1]" = "_muxrs" ]; then
    _muxrs "$@"
else
    compdef _muxrs muxrs
fi
