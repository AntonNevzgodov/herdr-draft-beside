# The shell of a new draft pane (open-draft.sh points ZDOTDIR here): hand over
# to the launcher before any prompt or startup file of the user's runs
exec bash "$DRAFT_LAUNCHER"
