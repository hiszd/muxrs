complete -c muxrs -s c -l config -d 'Path to a specific configuration file (muxrs.json)' -r
complete -c muxrs -l backend -d 'Backend to use: "tmux" (default) or "herdr"' -r
complete -c muxrs -l if-exists -d 'What to do when a workspace with the configured name already exists' -r -f -a "reuse\t'Reuse the existing workspace without changing its contents'
fail\t'Return an error instead of reusing the workspace'
replace\t'Destroy the existing workspace and recreate it'
prompt\t'Ask whether to replace an existing workspace, defaulting to reuse'
reconcile\t'Update the existing workspace to match the plan'"
complete -c muxrs -l completions -d 'Generate shell completions and exit' -r
complete -c muxrs -s g -l no-git -d 'Disable git mode (default: git mode is enabled)'
complete -c muxrs -s d -l debug -d 'Enable debug logging (shows INFO-level messages)'
complete -c muxrs -s f -l no-fallback -d 'Disable fallback to the default config in XDG_CONFIG_HOME'
complete -c muxrs -s a -l no-attach -d 'Don\'t attach to the tmux session after creation'
complete -c muxrs -s v -l verify -d 'Verify config file validity without creating a session'
complete -c muxrs -s p -l populate -d 'Populate a config file with default values'
complete -c muxrs -l print-schema -d 'Print the JSON Schema for muxrs.json and exit. (hidden — use `muxrs --print-schema > muxrs-schema.json`)'
complete -c muxrs -s h -l help -d 'Print help (see more with \'--help\')'
complete -c muxrs -s V -l version -d 'Print version'
