# One metadata walk. Keep each path intact, including tabs and newlines.
LC_ALL=C
export LC_ALL
cd -P "$root" || exit 1
printf '\000%s\000' "$token"
if stat --printf='' . >/dev/null 2>&1; then
    find . -xdev -exec stat --printf='16 %d %i %h %f %b %n\0' {} +
    result=$?
else
    # BSD stat emits one line per operand. Pair the metadata with the original
    # arguments so filenames never pass through a line-delimited stream.
    find . -xdev -exec sh -c '
        rows=$(stat -f "8 %d %i %l %Op %b" "$@") || exit 1
        printf "%s\n" "$rows" | while IFS= read -r row; do
            printf "%s %s\000" "$row" "$1"
            shift
        done
    ' scan {} +
    result=$?
fi
if [ "$result" -eq 0 ]; then
    printf 'done\000'
else
    printf 'partial\000'
fi
