#define LIMIT 87U
#define IS_HOT(x) ((x) > LIMIT)
#define STATUS(n) \
    IS_HOT(n)
#define JOIN(a,b) a ## b
#define LABEL(x) #x
