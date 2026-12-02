# List immediate children before walking deeper. Keep paths intact.
LC_ALL=C
export LC_ALL
cd -P "$root" || exit 1
printf '\000%s\000' "$token"
if find . -prune -printf '' >/dev/null 2>&1; then
    records() { find . -xdev "$@" -printf '0 %D %i %n %y %b %Ts %p\0'; }
else
    # BSD stat emits one line per operand. Pair the metadata with the original
    # arguments so filenames never pass through a line-delimited stream.
    records() { find . -xdev "$@" -exec sh -c '
        rows=$(stat -f "8 %d %i %l %Op %b %m" "$@") || exit 1
        printf "%s\n" "$rows" | while IFS= read -r row; do
            printf "%s %s\000" "$row" "$1"
            shift
        done
    ' scan {} +; }
fi
result=0
records \( -path . -o -prune \) || result=1
printf 'children\000'
records -path './*/*' || result=1
if [ "$result" -eq 0 ]; then
    printf 'done\000'
else
    printf 'partial\000'
fi
