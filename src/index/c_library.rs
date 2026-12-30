//! Exact C library spellings. Use only for external graph nodes, never to
//! discard source symbols, workspace implementations or user-defined macros.
use std::collections::HashSet;
use std::sync::LazyLock;

static FUNCTIONS: LazyLock<HashSet<&'static str>> = LazyLock::new(|| {
    // Keep header families together so additions are easy to review.
    [
        // stdio.h
        "remove rename tmpfile tmpnam fclose fflush fopen freopen setbuf setvbuf
         fprintf fscanf printf scanf snprintf sprintf sscanf vfprintf vfscanf
         vprintf vscanf vsnprintf vsprintf vsscanf fgetc fgets fputc fputs getc
         getchar gets putc putchar puts ungetc fread fwrite fgetpos fseek
         fsetpos ftell rewind clearerr feof ferror perror",
        // stdlib.h, inttypes.h
        "atof atoi atol atoll strtod strtof strtold strtol strtoll strtoul strtoull
         rand srand aligned_alloc calloc free malloc realloc abort atexit
         at_quick_exit exit _Exit getenv quick_exit system bsearch qsort
         abs labs llabs div ldiv lldiv mblen mbtowc wctomb mbstowcs wcstombs
         imaxabs imaxdiv strtoimax strtoumax wcstoimax wcstoumax",
        // string.h
        "memcpy memmove strcpy strncpy strcat strncat memcmp strcmp strcoll
         strncmp strxfrm memchr strchr strcspn strpbrk strrchr strspn strstr
         strtok memset strerror strlen memset_explicit memccpy strdup strndup",
        // ctype.h, wctype.h
        "isalnum isalpha isblank iscntrl isdigit isgraph islower isprint ispunct
         isspace isupper isxdigit tolower toupper iswalnum iswalpha iswblank
         iswcntrl iswctype iswdigit iswgraph iswlower iswprint iswpunct iswspace
         iswupper iswxdigit towlower towupper towctrans wctrans wctype",
        // wchar.h, uchar.h
        "fwprintf fwscanf swprintf swscanf vfwprintf vfwscanf vswprintf vswscanf
         vwprintf vwscanf wprintf wscanf fgetwc fgetws fputwc fputws fwide getwc
         getwchar putwc putwchar ungetwc wcstod wcstof wcstold wcstol wcstoll
         wcstoul wcstoull wcscpy wcsncpy wmemcpy wmemmove wcscat wcsncat wcscmp
         wcscoll wcsncmp wcsxfrm wmemcmp wcschr wcscspn wcspbrk wcsrchr wcsspn
         wcsstr wcstok wmemchr wcslen wmemset wcsftime btowc wctob mbsinit
         mbrlen mbrtowc wcrtomb mbsrtowcs wcsrtombs mbrtoc8 c8rtomb mbrtoc16
         c16rtomb mbrtoc32 c32rtomb",
        // time.h, locale.h, signal.h, setjmp.h, stdarg.h, assert.h
        "clock difftime mktime time timespec_get timespec_getres asctime ctime
         gmtime localtime strftime gmtime_r localtime_r setlocale localeconv
         signal raise setjmp longjmp va_start va_arg va_copy va_end assert",
        // fenv.h, math.h (type-generic macros)
        "feclearexcept fegetexceptflag feraiseexcept fesetexceptflag fetestexcept
         fegetround fesetround fegetenv feholdexcept fesetenv feupdateenv
         fpclassify isfinite isinf isnan isnormal signbit isgreater isgreaterequal
         isless islessequal islessgreater isunordered",
        // threads.h
        "call_once cnd_broadcast cnd_destroy cnd_init cnd_signal cnd_timedwait
         cnd_wait mtx_destroy mtx_init mtx_lock mtx_timedlock mtx_trylock
         mtx_unlock thrd_create thrd_current thrd_detach thrd_equal thrd_exit
         thrd_join thrd_sleep thrd_yield tss_create tss_delete tss_get tss_set",
        // stdatomic.h
        "atomic_init kill_dependency atomic_thread_fence atomic_signal_fence
         atomic_is_lock_free atomic_store atomic_load atomic_exchange
         atomic_compare_exchange_strong atomic_compare_exchange_weak
         atomic_fetch_add atomic_fetch_sub atomic_fetch_or atomic_fetch_xor
         atomic_fetch_and atomic_flag_test_and_set atomic_flag_clear",
    ]
    .into_iter()
    .flat_map(str::split_ascii_whitespace)
    .collect()
});

static MATH: LazyLock<HashSet<&'static str>> = LazyLock::new(|| {
    "acos asin atan atan2 cos sin tan acosh asinh atanh cosh sinh tanh exp exp2
     expm1 frexp ilogb ldexp log log10 log1p log2 logb modf scalbn scalbln
     cbrt fabs hypot pow sqrt erf erfc lgamma tgamma ceil floor nearbyint
     rint lrint llrint round lround llround trunc fmod remainder remquo
     copysign nan nextafter nexttoward fdim fmax fmin fma
     cacos casin catan ccos csin ctan cacosh casinh catanh ccosh csinh ctanh
     cexp clog cabs cpow csqrt carg cimag conj cproj creal"
        .split_ascii_whitespace()
        .collect()
});

pub(crate) fn contains(name: &str) -> bool {
    FUNCTIONS.contains(name)
        || MATH.contains(name)
        || name
            .strip_suffix(['f', 'l'])
            .is_some_and(|base| MATH.contains(base))
        || (name.starts_with("atomic_")
            && name
                .strip_suffix("_explicit")
                .is_some_and(|base| FUNCTIONS.contains(base)))
}
