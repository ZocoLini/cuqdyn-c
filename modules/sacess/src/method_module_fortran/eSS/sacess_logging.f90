! Fortran side of the sacess log facility (output/sacess_log.h).
!
! log_debug, log_info and log_warning print only in builds with
! SACESS_LOG_ENABLED (Debug); callers keep their WRITEs to the message
! buffer under #ifdef SACESS_LOG_ENABLED too, so release does no formatting.
! fatal_error prints "ERROR: ..." and exits with status 1 in every build.
MODULE sacess_logging
    USE iso_c_binding, ONLY: C_INT, C_CHAR, C_NULL_CHAR
    IMPLICIT NONE
    PRIVATE
    PUBLIC :: log_debug, log_info, log_warning, fatal_error

    INTEGER(C_INT), PARAMETER :: LEVEL_DEBUG = 0, LEVEL_INFO = 1, LEVEL_WARNING = 2

    INTERFACE
        SUBROUTINE sacess_log_message(level, msg) BIND(C, name="sacess_log_message")
            IMPORT :: C_INT, C_CHAR
            INTEGER(C_INT), VALUE :: level
            CHARACTER(KIND=C_CHAR), DIMENSION(*) :: msg
        END SUBROUTINE sacess_log_message

        SUBROUTINE sacess_fatal_message(msg) BIND(C, name="sacess_fatal_message")
            IMPORT :: C_CHAR
            CHARACTER(KIND=C_CHAR), DIMENSION(*) :: msg
        END SUBROUTINE sacess_fatal_message
    END INTERFACE

CONTAINS

    SUBROUTINE log_debug(msg)
        CHARACTER(*), INTENT(IN) :: msg
        CALL sacess_log_message(LEVEL_DEBUG, TRIM(msg)//C_NULL_CHAR)
    END SUBROUTINE log_debug

    SUBROUTINE log_info(msg)
        CHARACTER(*), INTENT(IN) :: msg
        CALL sacess_log_message(LEVEL_INFO, TRIM(msg)//C_NULL_CHAR)
    END SUBROUTINE log_info

    SUBROUTINE log_warning(msg)
        CHARACTER(*), INTENT(IN) :: msg
        CALL sacess_log_message(LEVEL_WARNING, TRIM(msg)//C_NULL_CHAR)
    END SUBROUTINE log_warning

    SUBROUTINE fatal_error(msg)
        CHARACTER(*), INTENT(IN) :: msg
        CALL sacess_fatal_message(TRIM(msg)//C_NULL_CHAR)
    END SUBROUTINE fatal_error

END MODULE sacess_logging
